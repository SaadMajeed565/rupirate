#!/bin/bash
# QA Phase 5: run cargo-mutants sequentially over the remaining thin packages.
# Started by worker b8d323b2; runs unattended, one log per package.
export PATH="$HOME/.cargo/bin:$PATH"
cd ~/workspace/rupirate
for pkg in rupirate-mailcoach-sdk rupirate-activitylog rupirate-tenancy rupirate-socialite; do
  echo "=== $pkg start $(date -u) ===" >> qa-phase45-mutants-chain.log
  TMPDIR=$HOME/workspace/mutants-tmp cargo mutants -p $pkg --timeout 300 --no-times > qa-phase45-mutants-$pkg.log 2>&1
  echo "=== $pkg exit $? $(date -u) ===" >> qa-phase45-mutants-chain.log
done
echo "=== chain done $(date -u) ===" >> qa-phase45-mutants-chain.log
