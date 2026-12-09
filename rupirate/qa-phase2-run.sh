#!/usr/bin/env bash
# Phase 2 functional sweep against the RUNNING release testbed (PID restored post-reboot).
# Writes PASS/FAIL lines to stdout; run with output tee'd to qa-phase2-raw.log.
set -u
BASE="http://127.0.0.1:8000"
W=/tmp/p2; mkdir -p $W
PASS=0; FAIL=0; SKIP=0
ck() { # ck <name> <want-code> <url> [curl args...]
  local name="$1" want="$2" url="$3"; shift 3
  local code
  code=$(curl -s -o $W/body.txt -w "%{http_code}" --max-time 30 "$@" "$url" 2>/dev/null || echo "000")
  if [ "$code" = "$want" ]; then echo "PASS $name ($code) $url"; PASS=$((PASS+1));
  else echo "FAIL $name (want $want got $code) $url -- $(head -c 300 $W/body.txt)"; FAIL=$((FAIL+1)); fi
}
ckb() { # ckb <name> <needle> <url> [curl args...]
  local name="$1" needle="$2" url="$3"; shift 3
  curl -s --max-time 30 "$@" "$url" -o $W/body.txt 2>/dev/null
  if grep -qF "$needle" $W/body.txt; then echo "PASS $name (contains '$needle') $url"; PASS=$((PASS+1));
  else echo "FAIL $name (missing '$needle') $url -- $(head -c 300 $W/body.txt)"; FAIL=$((FAIL+1)); fi
}
ckh() { # ckh <name> <header-needle> <url> [curl args...] — check response header
  local name="$1" needle="$2" url="$3"; shift 3
  curl -s -D $W/hdr.txt -o /dev/null --max-time 30 "$@" "$url" 2>/dev/null
  if grep -qi "$needle" $W/hdr.txt; then echo "PASS $name (header '$needle') $url"; PASS=$((PASS+1));
  else echo "FAIL $name (header '$needle' missing) $url -- $(head -c 300 $W/hdr.txt)"; FAIL=$((FAIL+1)); fi
}
note() { echo "NOTE $*"; }

echo "== A. auth setup =="
curl -s -c $W/cookies.txt "$BASE/login" -o $W/login.html --max-time 10
TOKEN=$(grep -o 'name="_token" value="[^"]*"' $W/login.html | head -1 | sed 's/.*value="//; s/"$//')
echo "login token len: ${#TOKEN}"
curl -s -c $W/cookies.txt -b $W/cookies.txt -X POST "$BASE/login" -d "email=admin@testbed.local&password=password&_token=$TOKEN" -o $W/body.txt -w "login POST: %{http_code}\n" --max-time 10
# wrong password (edge)
curl -s -c $W/badcookies.txt "$BASE/login" -o $W/login2.html --max-time 10
BTOKEN=$(grep -o 'name="_token" value="[^"]*"' $W/login2.html | head -1 | sed 's/.*value="//; s/"$//')
ck "login wrong password" 422 "$BASE/login" -c $W/badcookies.txt -b $W/badcookies.txt -X POST -d "email=admin@testbed.local&password=wrongpass&_token=$BTOKEN"
# fresh CSRF from authed page (rotates on login)
curl -s -b $W/cookies.txt "$BASE/uploads/new" -o $W/upload.html --max-time 10
CTOKEN=$(grep -o 'name="_token" value="[^"]*"' $W/upload.html | head -1 | sed 's/.*value="//; s/"$//')
echo "authed csrf len: ${#CTOKEN}"
# sanctum token
curl -s -b $W/cookies.txt -X POST "$BASE/tokens" -d "_token=$CTOKEN" -o $W/token.json --max-time 10 -w "POST /tokens: %{http_code}\n"
cat $W/token.json | head -c 200; echo
SANCTUM=$(python3 -c "import json;print(json.load(open('$W/token.json')).get('token',''))" 2>/dev/null)
echo "sanctum token len: ${#SANCTUM}"

echo "== B. public routes: happy + edge =="
ck "blog index" 200 "$BASE/blog"
ck "blog show seed-1" 200 "$BASE/blog/seed-post-1"
ck "blog show missing slug" 404 "$BASE/blog/no-such-post-xyz"
ck "blog show empty-ish slug" 404 "$BASE/blog/%20"
ckb "blog json-ld" "application/ld+json" "$BASE/blog/seed-post-1"
ck "blog show emoji slug?" 404 "$BASE/blog/%F0%9F%98%80"
ck "inspire" 200 "$BASE/inspire"
ckb "inspire has quote" "quote" "$BASE/inspire"
ck "health" 200 "$BASE/health"
ck "feed rss" 200 "$BASE/feed/blog"
ck "feed atom" 200 "$BASE/feed/blog?format=atom"
ck "feed json" 200 "$BASE/feed/blog?format=json"
ck "feed unknown name" 404 "$BASE/feed/no-such-feed"
ck "feed bad format" 400 "$BASE/feed/blog?format=xml2"
ck "sitemap" 200 "$BASE/sitemap.xml"
ck "site-search rust" 200 "$BASE/search?q=rust"
ck "site-search empty q" 200 "$BASE/search?q="
ck "site-search no results" 200 "$BASE/search?q=zzzqqqxxyy-no-match"
ck "site-search huge q" 200 "$BASE/search?q=$(python3 -c 'print("a"*2000)')"
ck "site-search xss q" 200 "$BASE/search?q=%3Cscript%3Ealert(1)%3C/script%3E"
ck "schedule-monitor" 200 "$BASE/schedule-monitor"
ck "robots" 200 "$BASE/robots.txt"
ckb "robots disallows admin" "Disallow: /admin" "$BASE/robots.txt"
ck "old-blog redirect" 301 "$BASE/old-blog"
ck "old-blog trailing slash" 301 "$BASE/old-blog/"
ck "unknown route" 404 "$BASE/definitely-not-a-route-xyz"
ck "api version" 200 "$BASE/api/version"
ck "api posts" 200 "$BASE/api/posts"
ck "api posts filter" 200 "$BASE/api/posts?filter[title]=seed-post-1"
ckb "api posts filter finds" "seed-post" "$BASE/api/posts?filter[title]=seed-post-1"
ck "api posts filter no-match" 200 "$BASE/api/posts?filter[title]=zzz-no-match-qqq"
ck "api posts sort title" 200 "$BASE/api/posts?sort=title"
ck "api posts sort bad field" 200 "$BASE/api/posts?sort=nonexistent_field"
ck "api posts page 99999" 200 "$BASE/api/posts?page=99999"
ck "api posts page 0" 200 "$BASE/api/posts?page=0"
ck "api posts per_page huge" 200 "$BASE/api/posts?per_page=100000"
ck "api post show 1" 200 "$BASE/api/posts/1"
ck "api post show missing" 404 "$BASE/api/posts/99999999"
ck "api post show non-numeric" 404 "$BASE/api/posts/abc"
ck "api search scout" 200 "$BASE/api/search?q=quick%20brown%20fox"
ck "api search empty" 200 "$BASE/api/search?q="
ck "api translated" 200 "$BASE/api/translated-posts"
ck "api settings site.name" 200 "$BASE/api/settings/site.name"
ck "api settings missing key" 404 "$BASE/api/settings/no.such.key.zzz"
ck "api settings empty key" 404 "$BASE/api/settings/"
ck "contact form" 200 "$BASE/contact"
ck "tenant no header" 200 "$BASE/tenant"
ck "tenant unknown header" 200 "$BASE/tenant" -H "X-Tenant: no-such-tenant-xyz"
ck "tenant acme header" 200 "$BASE/tenant" -H "X-Tenant: acme"
ck "tools page" 200 "$BASE/tools"
ckb "tools has google link" "google.com/calendar" "$BASE/tools"
ckb "tools christmas true" "true" "$BASE/tools"
ck "tools dump sqlite" 200 "$BASE/tools/dump"
ck "tools dump pg" 200 "$BASE/tools/dump-pg"
ck "tools dump mysql" 200 "$BASE/tools/dump-mysql"
ck "tools ssl-local" 200 "$BASE/tools/ssl-local"
ckb "ssl-local localhost true" "true" "$BASE/tools/ssl-local"
ck "tools screenshot no chrome" 200 "$BASE/tools/screenshot"
ckb "screenshot graceful" "chrome binary not found" "$BASE/tools/screenshot"
ck "tools pdf no chrome" 200 "$BASE/tools/pdf"
ckb "pdf graceful" "headless browser not found" "$BASE/tools/pdf"
ck "tools lighthouse no binary" 200 "$BASE/tools/lighthouse"
ckb "lighthouse graceful" "lighthouse binary not found" "$BASE/tools/lighthouse"
ck "exports xlsx" 200 "$BASE/exports/users.xlsx"
ck "exports csv" 200 "$BASE/exports/users.csv"
ck "exports ods" 200 "$BASE/exports/users.ods"
ck "exports simple csv" 200 "$BASE/exports/simple.csv"
ck "exports pdf-text" 200 "$BASE/exports/pdf-text"
ck "exports unknown ext" 404 "$BASE/exports/users.pdf"
ck "socialite facebook redirect" 302 "$BASE/auth/facebook"
ck "socialite unknown provider" 404 "$BASE/auth/no-such-provider"
ck "socialite callback no code" 400 "$BASE/auth/facebook/callback"
ck "framework mock redirect" 302 "$BASE/login/mock/redirect"
ck "login unknown provider redirect" 404 "$BASE/login/nope/redirect"

echo "== C. data-demo (rupirate-data) edge cases =="
ck "data-demo valid" 200 "$BASE/api/data-demo" -X POST -H 'Content-Type: application/json' -d '{"title":"Hello","body":"World"}'
ck "data-demo invalid empty" 422 "$BASE/api/data-demo" -X POST -H 'Content-Type: application/json' -d '{"title":"","body":""}'
ck "data-demo missing fields" 422 "$BASE/api/data-demo" -X POST -H 'Content-Type: application/json' -d '{}'
ck "data-demo malformed json" 400 "$BASE/api/data-demo" -X POST -H 'Content-Type: application/json' -d '{not json'
ck "data-demo empty body" 400 "$BASE/api/data-demo" -X POST -H 'Content-Type: application/json' -d ''
ck "data-demo huge title" 200 "$BASE/api/data-demo" -X POST -H 'Content-Type: application/json' -d "{\"title\":\"$(python3 -c 'print("x"*5000)')\",\"body\":\"b\"}"
ck "data-demo wrong type" 422 "$BASE/api/data-demo" -X POST -H 'Content-Type: application/json' -d '{"title":123,"body":[]}'
ck "data-demo GET not allowed" 405 "$BASE/api/data-demo"

echo "== D. auth-gated =="
ck "dashboard guest" 401 "$BASE/dashboard"
ck "dashboard authed" 200 "$BASE/dashboard" -b $W/cookies.txt
ck "admin analytics authed" 200 "$BASE/admin/analytics" -b $W/cookies.txt
ck "admin settings authed" 200 "$BASE/admin/settings" -b $W/cookies.txt
ck "admin mailcoach authed" 200 "$BASE/admin/mailcoach" -b $W/cookies.txt
ckb "mailcoach has list" "Testbed List" "$BASE/admin/mailcoach" -b $W/cookies.txt
ck "admin analytics guest" 401 "$BASE/admin/analytics"
ck "api me no token" 401 "$BASE/api/me"
ck "api me bad token" 401 "$BASE/api/me" -H "Authorization: Bearer 1|totallybogus"
ck "api me sanctum" 200 "$BASE/api/me" -H "Authorization: Bearer $SANCTUM"
ckb "api me is admin" "admin@testbed.local" "$BASE/api/me" -H "Authorization: Bearer $SANCTUM"
ck "api passport-me no token" 401 "$BASE/api/passport-me"
ck "billing invoices authed" 200 "$BASE/billing/invoices" -b $W/cookies.txt
ck "billing invoice pdf authed" 200 "$BASE/billing/invoices/1/pdf" -b $W/cookies.txt
ck "billing invoice pdf missing" 404 "$BASE/billing/invoices/999999/pdf" -b $W/cookies.txt
ck "billing subscription authed" 200 "$BASE/billing/subscription" -b $W/cookies.txt
ck "billing invoices guest" 401 "$BASE/billing/invoices"
ck "uploads list authed" 200 "$BASE/uploads" -b $W/cookies.txt
ck "uploads form authed" 200 "$BASE/uploads/new" -b $W/cookies.txt
ck "uploads guest" 401 "$BASE/uploads"

echo "== E. response-cache lead (A) =="
# clear cache via CLI first (done outside script too); check X-Cache behaviour on /blog
curl -s -D $W/h1.txt -o /dev/null "$BASE/blog" --max-time 10; echo "blog 1st X-Cache: $(grep -i '^x-cache' $W/h1.txt || echo NONE)"
curl -s -D $W/h2.txt -o /dev/null "$BASE/blog" --max-time 10; echo "blog 2nd X-Cache: $(grep -i '^x-cache' $W/h2.txt || echo NONE)"
curl -s -D $W/h3.txt -o /dev/null "$BASE/blog" -H "Cookie: session=guest-fake-cookie-value" --max-time 10; echo "blog 3rd (other cookie) X-Cache: $(grep -i '^x-cache' $W/h3.txt || echo NONE)"
# authed dashboard then guest — the leak test
ck "dashboard authed (pre-leak-test)" 200 "$BASE/dashboard" -b $W/cookies.txt
ck "dashboard guest AFTER authed hit (leak?)" 401 "$BASE/dashboard"
# cached public page must not leak Set-Cookie
curl -s -D $W/h4.txt -o /dev/null "$BASE/blog" --max-time 10; echo "cached blog set-cookie header: $(grep -i '^set-cookie' $W/h4.txt || echo NONE)"

echo "== F. ray lead (B) =="
wc -l ~/workspace/rupirate-testbed/services/ray-captured.jsonl
curl -s -o /dev/null -w "GET /tools: %{http_code}\n" --max-time 15 "$BASE/tools"
sleep 1
wc -l ~/workspace/rupirate-testbed/services/ray-captured.jsonl
tail -1 ~/workspace/rupirate-testbed/services/ray-captured.jsonl | head -c 400; echo

echo "== G. stripe webhook (cashier) =="
python3 ~/workspace/rupirate-testbed/services/mock-stripe-webhook.py invoice.paid "$BASE" 2>&1 | head -3
python3 ~/workspace/rupirate-testbed/services/mock-stripe-webhook.py customer.subscription.deleted "$BASE" 2>&1 | head -3
python3 ~/workspace/rupirate-testbed/services/mock-stripe-webhook.py customer.created "$BASE" 2>&1 | head -3
# tampered: valid signature over different body
python3 - "$BASE" <<'PYEOF'
import hashlib, hmac, json, time, urllib.request
secret = b"whsec_testbed123"
payload = json.dumps({"id":"evt_test123","object":"event","type":"invoice.paid","data":{"object":{"id":"in_test123","object":"invoice"}}}).encode()
ts = str(int(time.time()))
sig = hmac.new(secret, f"{ts}.{payload.decode()}".encode(), hashlib.sha256).hexdigest()
req = urllib.request.Request("http://127.0.0.1:8000/stripe/webhook", data=b'{"tampered":true}', headers={"Stripe-Signature": f"t={ts},v1={sig}", "Content-Type":"application/json"}, method="POST")
try:
    print("tampered body:", urllib.request.urlopen(req, timeout=10).status)
except urllib.error.HTTPError as e:
    print("tampered body:", e.code)
# wrong secret
sig2 = hmac.new(b"wrong-secret", f"{ts}.{payload.decode()}".encode(), hashlib.sha256).hexdigest()
req2 = urllib.request.Request("http://127.0.0.1:8000/stripe/webhook", data=payload, headers={"Stripe-Signature": f"t={ts},v1={sig2}", "Content-Type":"application/json"}, method="POST")
try:
    print("wrong secret:", urllib.request.urlopen(req2, timeout=10).status)
except urllib.error.HTTPError as e:
    print("wrong secret:", e.code)
# stale timestamp (2h old)
ts_old = str(int(time.time())-7200)
sig3 = hmac.new(secret, f"{ts_old}.{payload.decode()}".encode(), hashlib.sha256).hexdigest()
req3 = urllib.request.Request("http://127.0.0.1:8000/stripe/webhook", data=payload, headers={"Stripe-Signature": f"t={ts_old},v1={sig3}", "Content-Type":"application/json"}, method="POST")
try:
    print("stale ts:", urllib.request.urlopen(req3, timeout=10).status)
except urllib.error.HTTPError as e:
    print("stale ts:", e.code)
# no signature header
req4 = urllib.request.Request("http://127.0.0.1:8000/stripe/webhook", data=payload, headers={"Content-Type":"application/json"}, method="POST")
try:
    print("no signature:", urllib.request.urlopen(req4, timeout=10).status)
except urllib.error.HTTPError as e:
    print("no signature:", e.code)
# unknown event type, valid signature
payload5 = json.dumps({"id":"evt_x","object":"event","type":"something.weird","data":{"object":{}}}).encode()
sig5 = hmac.new(secret, f"{ts}.{payload5.decode()}".encode(), hashlib.sha256).hexdigest()
req5 = urllib.request.Request("http://127.0.0.1:8000/stripe/webhook", data=payload5, headers={"Stripe-Signature": f"t={ts},v1={sig5}", "Content-Type":"application/json"}, method="POST")
try:
    print("unknown event:", urllib.request.urlopen(req5, timeout=10).status, urllib.request.urlopen(req5, timeout=10).read()[:100])
except urllib.error.HTTPError as e:
    print("unknown event:", e.code, e.read()[:200])
PYEOF
# checkout (no stripe key) — needs fresh CSRF
curl -s -b $W/cookies.txt "$BASE/uploads/new" -o $W/upload2.html --max-time 10
CTOKEN2=$(grep -o 'name="_token" value="[^"]*"' $W/upload2.html | head -1 | sed 's/.*value="//; s/"$//')
ck "checkout no stripe key" 200 "$BASE/billing/checkout" -b $W/cookies.txt -X POST -d "_token=$CTOKEN2"

echo "== H. honeypot =="
curl -s "$BASE/contact" -o $W/contact.html --max-time 10
grep -o 'name="[^"]*"' $W/contact.html | sort -u | head
HFIELD=$(grep -o 'name="[^"]*" value=""' $W/contact.html | head -1 | sed 's/name="//; s/" value=""//')
TFIELD=$(grep -o 'name="[^"]*" value="[0-9][0-9.]*' $W/contact.html | head -1 | sed 's/name="//; s/" value="/=/')
echo "honeypot field: $HFIELD time field: $TFIELD"
TTOKEN=$(grep -o 'name="[^"]*" value="[0-9][0-9.]*[^"]*"' $W/contact.html | head -1 | sed 's/.*value="//; s/"$//')
# valid submit (empty honeypot + valid time token + csrf from the same page)
CT2=$(grep -o 'name="_token" value="[^"]*"' $W/contact.html | head -1 | sed 's/.*value="//; s/"$//')
echo "contact csrf len ${#CT2} time token: ${TTOKEN:0:20}..."
sleep 2
# need time field name
TNAME=$(grep -o '<input type="hidden" name="[^"]*"' $W/contact.html | head -1 | sed 's/.*name="//; s/"$//')
echo "time field name: $TNAME"
ck "contact valid submit" 200 "$BASE/contact" -c $W/cc.txt -b $W/cc.txt -X POST -d "_token=$CT2&$TNAME=$TTOKEN&message=hello"
ck "contact bot-filled honeypot" 422 "$BASE/contact" -X POST -d "_token=$CT2&$TNAME=$TTOKEN&$HFIELD=spam-bot&message=hello"
ck "contact missing time token" 422 "$BASE/contact" -X POST -d "_token=$CT2&message=hello"
ck "contact tampered time token" 422 "$BASE/contact" -X POST -d "_token=$CT2&$TNAME=9999999999.deadbeef&message=hello"
ck "contact no csrf" 419 "$BASE/contact" -X POST -d "$TNAME=$TTOKEN&message=hello"

echo "== I. sanctum ability + posts API edge =="
ck "POST /api/posts sanctum no-write?" 201 "$BASE/api/posts" -H "Authorization: Bearer $SANCTUM" -H 'Content-Type: application/json' -d '{"title":"QA2 probe post","body":"probe"}'
ck "POST /api/posts no token" 401 "$BASE/api/posts" -H 'Content-Type: application/json' -d '{"title":"x","body":"y"}'
ck "POST /api/posts duplicate slug?" 201 "$BASE/api/posts" -H "Authorization: Bearer $SANCTUM" -H 'Content-Type: application/json' -d '{"title":"QA2 probe post","body":"dup"}'
ck "POST /api/posts empty title" 422 "$BASE/api/posts" -H "Authorization: Bearer $SANCTUM" -H 'Content-Type: application/json' -d '{"title":"","body":"y"}'

echo "== J. uploads (image / spatie-image / optimizer / medialibrary) =="
python3 -c "import struct,zlib
def chunk(t,d):
    c=struct.pack('>I',len(d))+t+d; return c+struct.pack('>I',zlib.crc32(t+d)&0xffffffff)
ihdr=struct.pack('>IIBBBBB',4,4,8,2,0,0,0)
raw=b''.join(b'\x00'+b'\xff\x00\x00'*4 for _ in range(4))
png=b'\x89PNG\r\n\x1a\n'+chunk(b'IHDR',ihdr)+chunk(b'IDAT',zlib.compress(raw))+chunk(b'IEND',b'')
open('$W/red.png','wb').write(png)"
ls -l $W/red.png
curl -s -b $W/cookies.txt "$BASE/uploads/new" -o $W/upload3.html --max-time 10
CT3=$(grep -o 'name="_token" value="[^"]*"' $W/upload3.html | head -1 | sed 's/.*value="//; s/"$//')
curl -s -b $W/cookies.txt -X POST "$BASE/uploads" -F "_token=$CT3" -F "photo=@$W/red.png;type=image/png" -o $W/up.json -w "POST /uploads red png: %{http_code}\n" --max-time 20
head -c 500 $W/up.json; echo
# corrupt png
printf 'NOT A PNG AT ALL' > $W/corrupt.png
curl -s -b $W/cookies.txt -X POST "$BASE/uploads" -F "_token=$CT3" -F "photo=@$W/corrupt.png;type=image/png" -o $W/up2.txt -w "POST /uploads corrupt png: %{http_code}\n" --max-time 20
head -c 300 $W/up2.txt; echo
# empty file
: > $W/empty.png
curl -s -b $W/cookies.txt -X POST "$BASE/uploads" -F "_token=$CT3" -F "photo=@$W/empty.png;type=image/png" -o $W/up3.txt -w "POST /uploads empty png: %{http_code}\n" --max-time 20
head -c 300 $W/up3.txt; echo

echo "== K. export content checks =="
curl -s "$BASE/exports/users.xlsx" -o $W/u.xlsx --max-time 20; file $W/u.xlsx; python3 -c "print(open('$W/u.xlsx','rb').read(2))"
curl -s "$BASE/exports/users.csv" -o $W/u.csv --max-time 20; head -2 $W/u.csv; wc -l $W/u.csv
curl -s "$BASE/exports/users.ods" -o $W/u.ods --max-time 20; file $W/u.ods
curl -s "$BASE/exports/simple.csv" -o $W/s.csv --max-time 20; head -2 $W/s.csv
curl -s "$BASE/exports/pdf-text" -o $W/pt.txt --max-time 20; head -c 300 $W/pt.txt; echo
curl -s "$BASE/billing/invoices/1/pdf" -b $W/cookies.txt -o $W/inv.pdf --max-time 20; head -c 8 $W/inv.pdf; echo; ls -l $W/inv.pdf
curl -s "$BASE/feed/blog?format=json" -o $W/feed.json --max-time 10; head -c 300 $W/feed.json; echo
curl -s "$BASE/feed/blog?format=atom" -o $W/feed.atom --max-time 10; head -c 200 $W/feed.atom; echo

echo "== RESULT: PASS=$PASS FAIL=$FAIL =="
