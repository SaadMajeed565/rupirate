//! A minimal, bounded CBOR decoder for the two hostile shapes this
//! package parses: the attestation object and the COSE public key.
//!
//! It is deliberately not a general CBOR library. Indefinite lengths,
//! tags, floats, duplicate map keys, non-minimal integer encodings,
//! deep nesting, and trailing bytes are all refused, and every
//! allocation is bounded by caps checked before the bytes are read.
//! CTAP authenticators emit canonical CBOR, so strictness here costs
//! no legitimate credential.

/// The largest CBOR document this package decodes. Attestation
/// objects with attestation "none" are a few hundred bytes.
pub(crate) const MAX_CBOR_BYTES: usize = 64 * 1024;
const MAX_DEPTH: usize = 8;
const MAX_ITEMS: usize = 512;
const MAX_STRING_BYTES: usize = 16 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Value {
    Int(i64),
    Bytes(Vec<u8>),
    Text(String),
    Array(Vec<Value>),
    Map(Vec<(Value, Value)>),
    Bool(bool),
    Null,
}

impl Value {
    pub(crate) fn as_map(&self) -> Option<&[(Value, Value)]> {
        match self {
            Value::Map(entries) => Some(entries),
            _ => None,
        }
    }

    pub(crate) fn get_int(&self, key: i64) -> Option<&Value> {
        self.as_map()?
            .iter()
            .find(|(k, _)| *k == Value::Int(key))
            .map(|(_, v)| v)
    }

    pub(crate) fn get_text(&self, key: &str) -> Option<&Value> {
        self.as_map()?
            .iter()
            .find(|(k, _)| matches!(k, Value::Text(text) if text == key))
            .map(|(_, v)| v)
    }

    pub(crate) fn as_int(&self) -> Option<i64> {
        match self {
            Value::Int(value) => Some(*value),
            _ => None,
        }
    }

    pub(crate) fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            Value::Bytes(bytes) => Some(bytes),
            _ => None,
        }
    }

    pub(crate) fn as_text(&self) -> Option<&str> {
        match self {
            Value::Text(text) => Some(text),
            _ => None,
        }
    }
}

/// Decode exactly one CBOR item consuming the whole input.
pub(crate) fn decode(input: &[u8]) -> Option<Value> {
    if input.is_empty() || input.len() > MAX_CBOR_BYTES {
        return None;
    }
    let mut reader = Reader {
        input,
        pos: 0,
        items: 0,
    };
    let value = reader.value(0)?;
    if reader.pos != input.len() {
        return None;
    }
    Some(value)
}

/// Decode one CBOR item from the front of `input`, returning how many
/// bytes it consumed. Used for the COSE key inside authenticator
/// data, where extension data may follow.
pub(crate) fn decode_prefix(input: &[u8]) -> Option<(Value, usize)> {
    if input.is_empty() || input.len() > MAX_CBOR_BYTES {
        return None;
    }
    let mut reader = Reader {
        input,
        pos: 0,
        items: 0,
    };
    let value = reader.value(0)?;
    Some((value, reader.pos))
}

struct Reader<'a> {
    input: &'a [u8],
    pos: usize,
    items: usize,
}

impl Reader<'_> {
    fn byte(&mut self) -> Option<u8> {
        let byte = *self.input.get(self.pos)?;
        self.pos += 1;
        Some(byte)
    }

    fn take(&mut self, len: usize) -> Option<&[u8]> {
        let end = self.pos.checked_add(len)?;
        let slice = self.input.get(self.pos..end)?;
        self.pos = end;
        Some(slice)
    }

    /// The argument of a head byte, requiring the minimal encoding.
    fn argument(&mut self, additional: u8) -> Option<u64> {
        match additional {
            0..=23 => Some(u64::from(additional)),
            24 => {
                let value = u64::from(self.byte()?);
                (value >= 24).then_some(value)
            }
            25 => {
                let bytes = self.take(2)?;
                let value = u64::from(u16::from_be_bytes([bytes[0], bytes[1]]));
                (value > u64::from(u8::MAX)).then_some(value)
            }
            26 => {
                let bytes = self.take(4)?;
                let value = u64::from(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]));
                (value > u64::from(u16::MAX)).then_some(value)
            }
            27 => {
                let bytes = self.take(8)?;
                let value = u64::from_be_bytes(bytes.try_into().ok()?);
                (value > u64::from(u32::MAX)).then_some(value)
            }
            // 28 to 30 are reserved, 31 is indefinite length. Both
            // are refused: canonical CTAP CBOR uses neither.
            _ => None,
        }
    }

    fn value(&mut self, depth: usize) -> Option<Value> {
        if depth > MAX_DEPTH {
            return None;
        }
        self.items += 1;
        if self.items > MAX_ITEMS {
            return None;
        }
        let head = self.byte()?;
        let major = head >> 5;
        let additional = head & 0x1f;
        match major {
            0 => {
                let value = self.argument(additional)?;
                i64::try_from(value).ok().map(Value::Int)
            }
            1 => {
                let value = self.argument(additional)?;
                // -1 - value, refusing anything below i64::MIN.
                let magnitude = i64::try_from(value).ok()?;
                magnitude.checked_neg()?.checked_sub(1).map(Value::Int)
            }
            2 | 3 => {
                let len = usize::try_from(self.argument(additional)?).ok()?;
                if len > MAX_STRING_BYTES {
                    return None;
                }
                let bytes = self.take(len)?;
                if major == 2 {
                    Some(Value::Bytes(bytes.to_vec()))
                } else {
                    Some(Value::Text(String::from_utf8(bytes.to_vec()).ok()?))
                }
            }
            4 => {
                let len = usize::try_from(self.argument(additional)?).ok()?;
                if len > MAX_ITEMS {
                    return None;
                }
                let mut items = Vec::with_capacity(len.min(64));
                for _ in 0..len {
                    items.push(self.value(depth + 1)?);
                }
                Some(Value::Array(items))
            }
            5 => {
                let len = usize::try_from(self.argument(additional)?).ok()?;
                if len > MAX_ITEMS {
                    return None;
                }
                let mut entries: Vec<(Value, Value)> = Vec::with_capacity(len.min(64));
                for _ in 0..len {
                    let key = self.value(depth + 1)?;
                    // Map keys here are integers or short text. Any
                    // other key shape, and any duplicate, is refused
                    // so a second spelling of a field can never hide
                    // behind the first.
                    match &key {
                        Value::Int(_) => {}
                        Value::Text(text) if text.len() <= 64 => {}
                        _ => return None,
                    }
                    if entries.iter().any(|(existing, _)| *existing == key) {
                        return None;
                    }
                    let value = self.value(depth + 1)?;
                    entries.push((key, value));
                }
                Some(Value::Map(entries))
            }
            7 => match additional {
                20 => Some(Value::Bool(false)),
                21 => Some(Value::Bool(true)),
                22 => Some(Value::Null),
                // Floats and every other simple value are refused.
                _ => None,
            },
            // Major type 6 is tags. Refused.
            _ => None,
        }
    }
}
