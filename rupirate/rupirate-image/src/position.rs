//! The small concept types: [`Position`], [`BorderType`], and
//! [`WatermarkOptions`].

/// One of the nine anchor positions: where
/// [`crate::Image::crop_position`] takes its window from, and where
/// a watermark sits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Position {
    /// Top left corner.
    TopLeft,
    /// Top edge, centred.
    Top,
    /// Top right corner.
    TopRight,
    /// Left edge, centred vertically.
    Left,
    /// Centred.
    Center,
    /// Right edge, centred vertically.
    Right,
    /// Bottom left corner.
    BottomLeft,
    /// Bottom edge, centred.
    Bottom,
    /// Bottom right corner.
    BottomRight,
}

impl Position {
    /// The top-left corner of a `width` x `height` window inside an
    /// image of `image_width` x `image_height`, for a crop.
    pub(crate) fn crop_origin(
        self,
        image_width: u32,
        image_height: u32,
        width: u32,
        height: u32,
    ) -> (u32, u32) {
        let free_x = image_width.saturating_sub(width);
        let free_y = image_height.saturating_sub(height);
        let x = match self {
            Self::TopLeft | Self::Left | Self::BottomLeft => 0,
            Self::Top | Self::Center | Self::Bottom => free_x / 2,
            Self::TopRight | Self::Right | Self::BottomRight => free_x,
        };
        let y = match self {
            Self::TopLeft | Self::Top | Self::TopRight => 0,
            Self::Left | Self::Center | Self::Right => free_y / 2,
            Self::BottomLeft | Self::Bottom | Self::BottomRight => free_y,
        };
        (x, y)
    }

    /// The top-left corner of a `mark_width` x `mark_height` mark
    /// inside a `width` x `height` image, `padding_x`/`padding_y`
    /// px from the edges it touches. A centred axis ignores
    /// padding; oversized padding clamps to the edge.
    pub(crate) fn watermark_origin(
        self,
        width: u32,
        height: u32,
        mark_width: u32,
        mark_height: u32,
        padding_x: u32,
        padding_y: u32,
    ) -> (i64, i64) {
        let free_x = (width as i64 - mark_width as i64).max(0);
        let free_y = (height as i64 - mark_height as i64).max(0);
        let x = match self {
            Self::TopLeft | Self::Left | Self::BottomLeft => (padding_x as i64).min(free_x),
            Self::Top | Self::Center | Self::Bottom => free_x / 2,
            Self::TopRight | Self::Right | Self::BottomRight => (free_x - padding_x as i64).max(0),
        };
        let y = match self {
            Self::TopLeft | Self::Top | Self::TopRight => (padding_y as i64).min(free_y),
            Self::Left | Self::Center | Self::Right => free_y / 2,
            Self::BottomLeft | Self::Bottom | Self::BottomRight => {
                (free_y - padding_y as i64).max(0)
            }
        };
        (x, y)
    }
}

impl std::fmt::Display for Position {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::TopLeft => "top-left",
            Self::Top => "top",
            Self::TopRight => "top-right",
            Self::Left => "left",
            Self::Center => "center",
            Self::Right => "right",
            Self::BottomLeft => "bottom-left",
            Self::Bottom => "bottom",
            Self::BottomRight => "bottom-right",
        })
    }
}

impl std::str::FromStr for Position {
    type Err = String;

    /// Parse `top-left`, `top`, `top-right`, `left`, `center` (or
    /// `centre`), `right`, `bottom-left`, `bottom`, `bottom-right`.
    /// Case, spaces, and underscores are ignored.
    fn from_str(name: &str) -> Result<Self, Self::Err> {
        let key: String = name
            .chars()
            .filter(|c| !matches!(c, ' ' | '_' | '-'))
            .flat_map(|c| c.to_lowercase())
            .collect();
        Ok(match key.as_str() {
            "topleft" => Self::TopLeft,
            "top" => Self::Top,
            "topright" => Self::TopRight,
            "left" => Self::Left,
            "center" | "centre" => Self::Center,
            "right" => Self::Right,
            "bottomleft" => Self::BottomLeft,
            "bottom" => Self::Bottom,
            "bottomright" => Self::BottomRight,
            _ => return Err(format!("unknown position: {name}")),
        })
    }
}

/// How [`crate::Image::border`] applies a border.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BorderType {
    /// The border is drawn on top of the image edges. The canvas
    /// size does not change.
    Overlay,
    /// The image is shrunk to fit inside the border. The canvas size
    /// does not change.
    Shrink,
    /// The border is added outside the image. The canvas grows by
    /// twice the border size on each side.
    Expand,
}

impl std::fmt::Display for BorderType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Overlay => "overlay",
            Self::Shrink => "shrink",
            Self::Expand => "expand",
        })
    }
}

impl std::str::FromStr for BorderType {
    type Err = String;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        Ok(match name.trim().to_ascii_lowercase().as_str() {
            "overlay" => Self::Overlay,
            "shrink" => Self::Shrink,
            "expand" => Self::Expand,
            _ => return Err(format!("unknown border type: {name}")),
        })
    }
}

/// Options for [`crate::Image::watermark`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WatermarkOptions {
    /// Where the watermark sits. Default [`Position::BottomRight`].
    pub position: Position,
    /// Distance from the horizontal edges, in pixels. Default 10.
    pub padding_x: u32,
    /// Distance from the vertical edges, in pixels. Default 10.
    pub padding_y: u32,
    /// Opacity, 0.0 (transparent) to 1.0 (opaque). Default 1.0.
    pub opacity: f32,
    /// Resize the watermark to this width, keeping its aspect ratio
    /// when `height` is `None`. `None` keeps its own width.
    pub width: Option<u32>,
    /// Resize the watermark to this height, keeping its aspect ratio
    /// when `width` is `None`. `None` keeps its own height.
    pub height: Option<u32>,
}

impl Default for WatermarkOptions {
    fn default() -> Self {
        Self {
            position: Position::BottomRight,
            padding_x: 10,
            padding_y: 10,
            opacity: 1.0,
            width: None,
            height: None,
        }
    }
}

impl WatermarkOptions {
    /// Start from the defaults.
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the position.
    pub fn position(mut self, position: Position) -> Self {
        self.position = position;
        self
    }

    /// Set the same padding on both axes, in pixels.
    pub fn padding(mut self, padding: u32) -> Self {
        self.padding_x = padding;
        self.padding_y = padding;
        self
    }

    /// Set the horizontal and vertical padding separately, in pixels.
    pub fn padding_xy(mut self, padding_x: u32, padding_y: u32) -> Self {
        self.padding_x = padding_x;
        self.padding_y = padding_y;
        self
    }

    /// Set the opacity, 0.0 (transparent) to 1.0 (opaque). Values
    /// outside the range are clamped; NaN becomes 0.0.
    pub fn opacity(mut self, opacity: f32) -> Self {
        self.opacity = if opacity.is_nan() {
            0.0
        } else {
            opacity.clamp(0.0, 1.0)
        };
        self
    }

    /// Resize the watermark to `width` x `height`, keeping its aspect
    /// ratio inside that box.
    pub fn size(mut self, width: u32, height: u32) -> Self {
        self.width = Some(width);
        self.height = Some(height);
        self
    }

    /// Resize the watermark to this width, keeping its aspect ratio.
    pub fn width(mut self, width: u32) -> Self {
        self.width = Some(width);
        self
    }

    /// Resize the watermark to this height, keeping its aspect ratio.
    pub fn height(mut self, height: u32) -> Self {
        self.height = Some(height);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr as _;

    #[test]
    fn names_round_trip() {
        for position in [
            Position::TopLeft,
            Position::Top,
            Position::TopRight,
            Position::Left,
            Position::Center,
            Position::Right,
            Position::BottomLeft,
            Position::Bottom,
            Position::BottomRight,
        ] {
            assert_eq!(Position::from_str(&position.to_string()), Ok(position));
        }
        assert_eq!(BorderType::from_str("expand"), Ok(BorderType::Expand));
        assert_eq!(BorderType::Expand.to_string(), "expand");
    }

    #[test]
    fn watermark_padding_clamps_inside() {
        assert_eq!(
            Position::TopLeft.watermark_origin(100, 80, 20, 20, 10_000, 10_000),
            (80, 60)
        );
        assert_eq!(
            Position::BottomRight.watermark_origin(100, 80, 20, 20, 10, 10),
            (70, 50)
        );
        assert_eq!(Position::Center.crop_origin(100, 80, 20, 20), (40, 30));
    }

    #[test]
    fn origins_anchor_and_clamp() {
        // 100x80 image, 20x20 mark, 10px padding.
        assert_eq!(
            Position::TopLeft.watermark_origin(100, 80, 20, 20, 10, 10),
            (10, 10)
        );
        assert_eq!(
            Position::BottomRight.watermark_origin(100, 80, 20, 20, 10, 10),
            (70, 50)
        );
        assert_eq!(
            Position::Center.watermark_origin(100, 80, 20, 20, 10, 10),
            (40, 30)
        );
        assert_eq!(
            Position::Top.watermark_origin(100, 80, 20, 20, 10, 10),
            (40, 10)
        );
        assert_eq!(
            Position::Left.watermark_origin(100, 80, 20, 20, 10, 10),
            (10, 30)
        );
        // Oversized padding clamps to the far edge, never off-canvas.
        assert_eq!(
            Position::TopLeft.watermark_origin(100, 80, 20, 20, 10_000, 10_000),
            (80, 60)
        );
        assert_eq!(
            Position::BottomRight.watermark_origin(100, 80, 20, 20, 10_000, 10_000),
            (0, 0)
        );
    }

    #[test]
    fn position_names_round_trip() {
        for position in [
            Position::TopLeft,
            Position::Top,
            Position::TopRight,
            Position::Left,
            Position::Center,
            Position::Right,
            Position::BottomLeft,
            Position::Bottom,
            Position::BottomRight,
        ] {
            assert_eq!(Position::from_str(&position.to_string()), Ok(position));
        }
        assert_eq!(
            Position::from_str("Bottom_Right"),
            Ok(Position::BottomRight)
        );
        assert!(Position::from_str("middle").is_err());
    }
}
