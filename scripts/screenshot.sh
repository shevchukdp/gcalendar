#!/usr/bin/env bash
#
# gcalendar screenshot capture — documentation frames via the built-in
# `--screenshot` capture mode of the release binary.
#
# The app renders its GUI headlessly (Xvfb + software GL) from an in-memory
# demo snapshot, waits SCREENSHOT_FRAMES frames, then writes the PNG and
# exits. No account, no network, no keyring involved. See docs/screenshots.md.
#
# Usage:
#   scripts/screenshot.sh all [outdir]
#       Capture the standard 7-frame documentation set into <outdir>
#       (default: docs/ in the repo — the frame set shipped with the README).
#
#   scripts/screenshot.sh one --view <month|week|day|agenda>
#                             [--locale <en|ru|uk|de>] [--out <path.png>]
#       Capture a single frame.
#
#   scripts/screenshot.sh features [outdir]
#       Capture the 0.3.0 feature-state shots (Obsidian agenda + settings,
#       Share modal, detail Join CTA, reminder toasts) into <outdir>
#       (default: docs/) via the headless `feature_shots` test harness —
#       no binary, no X server needed.
#
# Options (accepted in any position):
#   --bin <path>        gcalendar binary
#                       (default: $GCALENDAR_BIN, else <repo>/target/release/gcalendar)
#   --timeout <secs>    per-capture timeout (default: 120)
#
# Exit codes: 0 = all captures ok, 1 = one or more captures failed,
#             2 = usage or environment error.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

VIEWS=(month week day agenda)
LOCALES=(en ru uk de)

TIMEOUT_SECS=120
BIN="${GCALENDAR_BIN:-$REPO_ROOT/target/release/gcalendar}"

# The standard documentation frame set (C5, "7 frames"): the seven PNGs
# referenced by README.md and docs/. `screenshot-week.png` is the README
# hero shot, `screenshot.png` the generic week frame — same parameters,
# two files, kept in sync as a set.
FRAMES=(
  "screenshot.png|week|en"
  "screenshot-week.png|week|en"
  "screenshot-month.png|month|en"
  "screenshot-day.png|day|en"
  "screenshot-agenda.png|agenda|en"
  "screenshot-ru.png|week|ru"
  "screenshot-de.png|month|de"
)

# Feature-state frames (0.3.0): written by the headless `feature_shots`
# test harness (GCAL_SHOTS_DIR=<outdir> cargo test --bin gcalendar
# feature_shots), not by the binary — no X server needed.
FEATURE_FRAMES=(
  screenshot-obsidian.png
  screenshot-obsidian-settings.png
  screenshot-share.png
  screenshot-detail-join.png
  screenshot-reminder.png
)

die() { echo "screenshot.sh: $*" >&2; exit 2; }

usage() {
  sed -n '3,31p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
  exit 2
}

human_size() {
  local bytes="$1"
  if (( bytes >= 1048576 )); then
    awk -v b="$bytes" 'BEGIN { printf "%.1fM", b / 1048576 }'
  elif (( bytes >= 1024 )); then
    awk -v b="$bytes" 'BEGIN { printf "%.0fK", b / 1024 }'
  else
    echo "${bytes}B"
  fi
}

# Sanity-check a captured file: exists, >20KB, valid PNG magic bytes.
# Returns 0 ok, non-zero with a reason on stderr.
check_png() {
  local f="$1" size magic
  [[ -f "$f" ]] || { echo "file not written"; return 1; }
  size=$(stat -c%s "$f" 2>/dev/null || echo 0)
  (( size > 20480 )) || { echo "suspiciously small (${size} bytes)"; return 1; }
  magic=$(head -c 8 "$f" | od -An -tx1 | tr -d ' \n')
  [[ "$magic" == "89504e470d0a1a0a" ]] || { echo "not a PNG (magic: $magic)"; return 1; }
  return 0
}

# capture <out.png> <view> <locale> — runs one headless capture.
# Echoes "ok <size>" or "fail <reason>"; app output is shown on stderr on fail.
capture() {
  local out="$1" view="$2" locale="$3" log rc reason
  rm -f "$out"
  log=$(mktemp)
  if ! timeout "$TIMEOUT_SECS" xvfb-run -a "$BIN" \
        --screenshot "$out" --view "$view" --locale "$locale" \
        >"$log" 2>&1; then
    rc=$?
    reason="exit $rc"
    (( rc == 124 )) && reason="timeout after ${TIMEOUT_SECS}s"
    echo "fail $reason"
    [[ -s "$log" ]] && sed 's/^/    | /' "$log" >&2
    rm -f "$log"
    return 1
  fi
  rm -f "$log"
  if ! reason=$(check_png "$out"); then
    echo "fail $reason"
    return 1
  fi
  echo "ok $(stat -c%s "$out")"
  return 0
}

# Print one summary row and track pass/fail counts.
report() {
  local frame="$1" view="$2" locale="$3" path="$4" result="$5"
  local size status
  if [[ "$result" == ok* ]]; then
    size=$(human_size "${result#ok }")
    status="ok"
  else
    size="-"
    status="FAIL (${result#fail })"
  fi
  printf '%-24s %-8s %-7s %-44s %8s  %s\n' \
    "$frame" "$view" "$locale" "$path" "$size" "$status"
  [[ "$status" == ok ]] || FAILED=$((FAILED + 1))
}

validate_view() {
  local v="$1"
  local x
  for x in "${VIEWS[@]}"; do [[ "$x" == "$v" ]] && return 0; done
  die "--view expects ${VIEWS[*]}, got '$v'"
}

validate_locale() {
  local l="$1" x
  for x in "${LOCALES[@]}"; do [[ "$x" == "$l" ]] && return 0; done
  die "--locale expects ${LOCALES[*]}, got '$l' (unknown locales fall back to en in-app; refusing to capture a misleading frame)"
}

main() {
  local cmd="${1:-}"
  [[ -n "$cmd" ]] || usage
  shift

  local outdir="" view="" locale="en" out=""
  local positional=()
  while (( $# )); do
    case "$1" in
      --bin)     BIN="${2:?--bin needs a path}"; shift 2 ;;
      --timeout) TIMEOUT_SECS="${2:?--timeout needs seconds}"; shift 2 ;;
      --view)    view="${2:?--view needs a value}"; shift 2 ;;
      --locale)  locale="${2:?--locale needs a value}"; shift 2 ;;
      --out)     out="${2:?--out needs a path}"; shift 2 ;;
      -h|--help) usage ;;
      *)         positional+=("$1"); shift ;;
    esac
  done

  # `features` runs the headless test harness — it needs neither xvfb-run
  # nor a built binary, so it returns before those checks.
  if [[ "$cmd" == "features" ]]; then
    outdir="${positional[0]:-$REPO_ROOT/docs}"
    mkdir -p "$outdir"
    echo "capturing feature shots into $outdir (headless harness) ..." >&2
    if ! GCAL_SHOTS_DIR="$outdir" cargo test --manifest-path "$REPO_ROOT/Cargo.toml" \
          --bin gcalendar feature_shots -- --nocapture --test-threads=1 >&2; then
      die "feature-shot harness failed (see output above)"
    fi
    local ftotal=0 fFAILED=0 fname fpath freason
    for fname in "${FEATURE_FRAMES[@]}"; do
      fpath="$outdir/$fname"
      ftotal=$((ftotal + 1))
      if freason=$(check_png "$fpath"); then
        # `wc -c` (not `stat -c%s`) — the size fallback works on macOS too.
        printf '%-34s %8s  ok\n' "$fname" "$(human_size "$(wc -c < "$fpath" | tr -d '[:space:]')")"
      else
        printf '%-34s %8s  FAIL (%s)\n' "$fname" "-" "$freason"
        fFAILED=$((fFAILED + 1))
      fi
    done
    echo
    if (( fFAILED > 0 )); then
      echo "$((ftotal - fFAILED))/$ftotal feature shots ok." >&2
      exit 1
    fi
    echo "$ftotal/$ftotal feature shots ok."
    exit 0
  fi

  command -v xvfb-run >/dev/null 2>&1 \
    || die "xvfb-run not found — install xvfb (e.g. 'apt install xvfb') or run on a machine with an X display"
  [[ -x "$BIN" ]] \
    || die "gcalendar binary not found or not executable: $BIN (build it, or pass --bin / set GCALENDAR_BIN)"

  local total=0 FAILED=0

  case "$cmd" in
    all)
      outdir="${positional[0]:-$REPO_ROOT/docs}"
      mkdir -p "$outdir"
      local frame name view_ locale_ path result
      for frame in "${FRAMES[@]}"; do
        IFS='|' read -r name view_ locale_ <<<"$frame"
        path="$outdir/$name"
        echo "capturing $path ($view_/$locale_) ..." >&2
        total=$((total + 1))
        result=$(capture "$path" "$view_" "$locale_") || true
        report "$name" "$view_" "$locale_" "$path" "$result"
      done
      ;;
    one)
      [[ -n "$view" ]] || die "one: --view is required"
      validate_view "$view"
      validate_locale "$locale"
      if [[ -z "$out" ]]; then
        if [[ -n "${positional[0]:-}" ]]; then
          out="${positional[0]}"
        else
          out="$REPO_ROOT/docs/screenshot-$view"
        fi
        [[ "$out" == *.png ]] || out="$out.png"
      fi
      mkdir -p "$(dirname "$out")"
      echo "capturing $out ($view/$locale) ..." >&2
      total=$((total + 1))
      result=$(capture "$out" "$view" "$locale") || true
      report "$(basename "$out")" "$view" "$locale" "$out" "$result"
      ;;
    *)
      usage
      ;;
  esac

  echo
  if (( FAILED > 0 )); then
    echo "$((total - FAILED))/$total captures ok." >&2
    exit 1
  fi
  echo "$total/$total captures ok."
}

main "$@"