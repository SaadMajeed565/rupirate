#!/usr/bin/env bash
# Phase 2 round 2: retest harness bugs + cache/ray leads cleanly.
set -u
BASE="http://127.0.0.1:8000"
W=/tmp/p2; mkdir -p $W
PASS=0; FAIL=0
ck() { local name="$1" want="$2" url="$3"; shift 3
  local code; code=$(curl -s -o $W/b2.txt -w "%{http_code}" --max-time 60 "$@" "$url" 2>/dev/null || echo "000")
  if [ "$code" = "$want" ]; then echo "PASS $name ($code)"; PASS=$((PASS+1));
  else echo "FAIL $name (want $want got $code) -- $(head -c 300 $W/b2.txt)"; FAIL=$((FAIL+1)); fi }

echo "== login wrong-password follow-up =="
curl -s -c $W/bc.txt "$BASE/login" -o $W/l2.html --max-time 10
BT=$(grep -o 'name="_token" value="[^"]*"' $W/l2.html | head -1 | sed 's/.*value="//; s/"$//')
curl -s -c $W/bc.txt -b $W/bc.txt -X POST "$BASE/login" -d "email=admin@testbed.local&password=wrongpass&_token=$BT" -o /dev/null -w "wrong-pass POST: %{http_code} redirect: %{redirect_url}\n" --max-time 10
ck "dashboard still guest after wrong pass" 401 "$BASE/dashboard" -b $W/bc.txt
# login as simon (second account)
curl -s -c $W/sc.txt "$BASE/login" -o $W/l3.html --max-time 10
ST=$(grep -o 'name="_token" value="[^"]*"' $W/l3.html | head -1 | sed 's/.*value="//; s/"$//')
curl -s -c $W/sc.txt -b $W/sc.txt -X POST "$BASE/login" -d "email=simon@testbed.local&password=password&_token=$ST" -o /dev/null -w "simon login POST: %{http_code}\n" --max-time 10
ck "simon dashboard" 200 "$BASE/dashboard" -b $W/sc.txt

echo "== honeypot (with session cookies) =="
curl -s -c $W/hc.txt "$BASE/contact" -o $W/ch.html --max-time 10
CT=$(grep -o 'name="_token" value="[^"]*"' $W/ch.html | head -1 | sed 's/.*value="//; s/"$//')
TT=$(grep -o 'name="honeypot_time" value="[^"]*"' $W/ch.html | head -1 | sed 's/.*value="//; s/"$//')
echo "csrf=${#CT} time-token=${TT:0:25}..."
sleep 2
ck "contact valid submit" 200 "$BASE/contact" -b $W/hc.txt -X POST -d "_token=$CT&honeypot_time=$TT&name=Tester&message=hello"
# fresh page for each bot attempt (token is time-based; reuse ok within window, but re-fetch anyway)
curl -s -c $W/hc2.txt "$BASE/contact" -o $W/ch2.html --max-time 10
CT2=$(grep -o 'name="_token" value="[^"]*"' $W/ch2.html | head -1 | sed 's/.*value="//; s/"$//')
TT2=$(grep -o 'name="honeypot_time" value="[^"]*"' $W/ch2.html | head -1 | sed 's/.*value="//; s/"$//')
sleep 2
ck "contact bot-filled honeypot" 422 "$BASE/contact" -b $W/hc2.txt -X POST -d "_token=$CT2&honeypot_time=$TT2&extra_email=spam-bot&message=hello"
ck "contact missing time token" 422 "$BASE/contact" -b $W/hc2.txt -X POST -d "_token=$CT2&message=hello"
ck "contact tampered time token" 422 "$BASE/contact" -b $W/hc2.txt -X POST -d "_token=$CT2&honeypot_time=9999999999.deadbeefdeadbeef&message=hello"
ck "contact too-fast submit (fresh token, 0s)" 422 "$BASE/contact" -b $W/hc2.txt -X POST -d "_token=$CT2&honeypot_time=$TT2&message=hello"
ck "contact no csrf" 419 "$BASE/contact" -b $W/hc2.txt -X POST -d "honeypot_time=$TT2&message=hello"

echo "== posts API with status field =="
# re-login admin for sanctum token
curl -s -c $W/ac.txt "$BASE/login" -o $W/la.html --max-time 10
AT=$(grep -o 'name="_token" value="[^"]*"' $W/la.html | head -1 | sed 's/.*value="//; s/"$//')
curl -s -c $W/ac.txt -b $W/ac.txt -X POST "$BASE/login" -d "email=admin@testbed.local&password=password&_token=$AT" -o /dev/null --max-time 10
curl -s -b $W/ac.txt "$BASE/uploads/new" -o $W/uh.html --max-time 10
CT3=$(grep -o 'name="_token" value="[^"]*"' $W/uh.html | head -1 | sed 's/.*value="//; s/"$//')
SANCTUM=$(curl -s -b $W/ac.txt -X POST "$BASE/tokens" -d "_token=$CT3" --max-time 10 | python3 -c "import json,sys;print(json.load(sys.stdin).get('token',''))")
echo "sanctum len ${#SANCTUM}"
ck "POST /api/posts valid" 201 "$BASE/api/posts" -H "Authorization: Bearer $SANCTUM" -H 'Content-Type: application/json' -d '{"title":"QA2 probe post","body":"probe body","status":"published"}'
cat $W/b2.txt | head -c 300; echo
ck "POST /api/posts duplicate title" 201 "$BASE/api/posts" -H "Authorization: Bearer $SANCTUM" -H 'Content-Type: application/json' -d '{"title":"QA2 probe post","body":"second","status":"published"}'
cat $W/b2.txt | head -c 300; echo
ck "POST /api/posts empty title" 422 "$BASE/api/posts" -H "Authorization: Bearer $SANCTUM" -H 'Content-Type: application/json' -d '{"title":"","body":"y","status":"published"}'
ck "POST /api/posts missing status" 422 "$BASE/api/posts" -H "Authorization: Bearer $SANCTUM" -H 'Content-Type: application/json' -d '{"title":"t","body":"y"}'
HUGE=$(python3 -c 'print("z"*100000)')
ck "POST /api/posts huge title 100k" 201 "$BASE/api/posts" -H "Authorization: Bearer $SANCTUM" -H 'Content-Type: application/json' -d "{\"title\":\"$HUGE\",\"body\":\"y\",\"status\":\"draft\"}"
cat $W/b2.txt | head -c 200; echo
ck "POST /api/posts bad status value" 422 "$BASE/api/posts" -H "Authorization: Bearer $SANCTUM" -H 'Content-Type: application/json' -d '{"title":"t","body":"y","status":"bogus-status"}'

echo "== socialite callback detail =="
curl -s -o $W/soc.txt -w "callback no code: %{http_code}\n" --max-time 10 "$BASE/auth/facebook/callback"
head -c 300 $W/soc.txt; echo
curl -s -o $W/soc2.txt -w "callback fake code: %{http_code}\n" --max-time 10 "$BASE/auth/facebook/callback?code=fake123&state=x"
head -c 300 $W/soc2.txt; echo

echo "== response-cache: Set-Cookie replay test =="
cd ~/workspace/rupirate-testbed
./target/release/rupirate-testbed response-cache:clear 2>&1 | tail -1
curl -s -D $W/c1.txt -o /dev/null --max-time 15 "$BASE/blog"
echo "fresh client A 1st hit: $(grep -i '^x-cache' $W/c1.txt); $(grep -i '^set-cookie' $W/c1.txt | head -2 | tr '\n' '|')"
curl -s -D $W/c2.txt -o /dev/null --max-time 15 "$BASE/blog"
echo "fresh client B 2nd hit: $(grep -i '^x-cache' $W/c2.txt); $(grep -i '^set-cookie' $W/c2.txt | head -2 | tr '\n' '|')"
A_COOKIE=$(grep -i '^set-cookie' $W/c1.txt | head -1); B_COOKIE=$(grep -i '^set-cookie' $W/c2.txt | head -1)
if [ "$A_COOKIE" = "$B_COOKIE" ] && [ -n "$A_COOKIE" ]; then echo "RESULT: cached response replays IDENTICAL Set-Cookie to a different client"; else echo "RESULT: Set-Cookie differs or absent (A='$A_COOKIE' B='$B_COOKIE')"; fi
# forget one URL then re-check MISS
./target/release/rupirate-testbed response-cache:forget http://127.0.0.1:8000/blog 2>&1 | tail -1
curl -s -D $W/c3.txt -o /dev/null --max-time 15 "$BASE/blog"
echo "after forget: $(grep -i '^x-cache' $W/c3.txt || echo NO-X-CACHE-HEADER)"

echo "== ray clean test =="
./target/release/rupirate-testbed response-cache:clear 2>&1 | tail -1
BEFORE=$(wc -l < ~/workspace/rupirate-testbed/services/ray-captured.jsonl)
curl -s -o /dev/null -w "GET /tools (cold cache): %{http_code}\n" --max-time 15 "$BASE/tools"
sleep 2
AFTER=$(wc -l < ~/workspace/rupirate-testbed/services/ray-captured.jsonl)
echo "ray-captured lines before=$BEFORE after=$AFTER"
tail -1 ~/workspace/rupirate-testbed/services/ray-captured.jsonl | head -c 300; echo
curl -s -o /dev/null -w "GET /tools (warm cache): %{http_code}\n" --max-time 15 "$BASE/tools"
sleep 1
echo "lines after warm hit: $(wc -l < ~/workspace/rupirate-testbed/services/ray-captured.jsonl)"

echo "== RESULT: PASS=$PASS FAIL=$FAIL =="
