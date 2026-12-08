#!/bin/sh
# Test helper: records its argv to $STUB_CHROME_ARGS_FILE, then hands off
# to the real stub. Only the view test uses this script, so the env var
# has exactly one writer.
printf '%s\n' "$@" >> "$STUB_CHROME_ARGS_FILE"
exec "$(dirname "$0")/stub-chrome.sh" "$@"
