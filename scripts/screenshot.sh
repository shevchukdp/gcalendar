#!/usr/bin/env bash
#
# gcalendar screenshot capture — GM3 Svelte GUI frames captured headlessly
# from the built Vite frontend (`dist/`) through the Python Playwright harness
# in scripts/screenshot_harness.py (headless Chromium + deterministic mock
# IPC demo snapshot; no Tauri, network, keyring, or database involved).
#
# Usage:
#   scripts/screenshot.sh all [outdir] [--build]
#       Capture the standard 7-frame documentation set into <outdir>
#       (default: docs/ in the repo — the frame set shipped with the README).
#
#   scripts/screenshot.sh one --view <month|week|day|agenda>
#                             [--locale <en|ru|uk|de>] [--out <path.png>]
#                             [--build]
#       Capture a single frame.
#
#   scripts/screenshot.sh features [outdir] [--build]
#       Capture the feature-state frames (sync log window, Obsidian agenda +
#       settings, calendar context menu, event detail Join CTA, tray popover
#       reminder spotlight) into <outdir> (default: docs/).
#
# Options (accepted in any position):
#   --build             Run `npm run build` first to refresh dist/.
#   --timeout <secs>    accepted for compatibility (per-capture timeout is
#                       enforced by the harness).
#   --python <path>     Python interpreter with playwright installed
#                       (default: $SCREENSHOT_PYTHON, else python3).
#
# Exit codes: 0 = all captures ok, 1 = one or more captures failed,
#             2 = usage or environment error.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
HARNESS="$REPO_ROOT/scripts/screenshot_harness.py"

VIEWS=(month week day agenda)
LOCALES=(en ru uk de)

PYTHON_BIN="${SCREENSHOT_PYTHON:-python3}"
BUILD=0
TIMEOUT_SECS=120

FRAMES=(
  screenshot.png
  screenshot-week.png
  screenshot-month.png
  screenshot-day.png
  screenshot-agenda.png
  screenshot-ru.png
  screenshot-de.png
)

FEATURE_FRAMES=(
  screenshot-logwindow.png
  screenshot-obsidian.png
  screenshot-obsidian-settings.png
  screenshot-share.png
  screenshot-detail-join.png
  screenshot-reminder.png
)

die() { echo "screenshot.sh: $*" >&2; exit 2; }

usage() {
  sed -n '3,32p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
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
check_png() {
  local f="$1" size magic
  [[ -f "$f" ]] || { echo "file not written"; return 1; }
  size=$(stat -c%s "$f" 2>/dev/null || echo 0)
  (( size > 20480 )) || { echo "suspiciously small (${size} bytes)"; return 1; }
  magic=$(head -c 8 "$f" | od -An -tx1 | tr -d ' \n')
  [[ "$magic" == "89504e470d0a1a0a" ]] || { echo "not a PNG (magic: $magic)"; return 1; }
  return 0
}

run_harness() {
  local outdir="$1" mode="$2"
  if (( BUILD == 1 )); then
    echo "building Vite/Svelte frontend (npm run build) ..." >&2
    ( cd "$REPO_ROOT" && npm run build ) >&2
  fi
  if [[ ! -f "$REPO_ROOT/dist/index.html" ]]; then
    die "dist/index.html not found — run this script with --build (npm run build) first"
  fi
  "$PYTHON_BIN" "$HARNESS" "$mode" "$outdir" >&2
}

main() {
  local cmd="${1:-}"
  [[ -n "$cmd" ]] || usage
  shift

  local outdir="" view="" locale="en" out=""
  local positional=()
  while (( $# )); do
    case "$1" in
      --build)   BUILD=1; shift ;;
      --timeout) TIMEOUT_SECS="${2:?--timeout needs seconds}"; shift 2 ;;
      --python)  PYTHON_BIN="${2:?--python needs a path}"; shift 2 ;;
      --view)    view="${2:?--view needs a value}"; shift 2 ;;
      --locale)  locale="${2:?--locale needs a value}"; shift 2 ;;
      --out)     out="${2:?--out needs a path}"; shift 2 ;;
      -h|--help) usage ;;
      *)         positional+=("$1"); shift ;;
    esac
  done

  local rc=0
  case "$cmd" in
    all)
      outdir="${positional[0]:-$REPO_ROOT/docs}"
      mkdir -p "$outdir"
      run_harness "$outdir" all || rc=$?
      ;;
    features)
      outdir="${positional[0]:-$REPO_ROOT/docs}"
      mkdir -p "$outdir"
      run_harness "$outdir" features || rc=$?
      ;;
    one)
      [[ -n "$view" ]] || die "one: --view is required"
      local x
      for x in "${VIEWS[@]}"; do [[ "$x" == "$view" ]] && break; done
      [[ "${x:-}" == "$view" ]] || die "--view expects ${VIEWS[*]}, got '$view'"
      for x in "${LOCALES[@]}"; do [[ "$x" == "$locale" ]] && break; done
      [[ "${x:-}" == "$locale" ]] || die "--locale expects ${LOCALES[*]}, got '$locale'"
      if [[ -z "$out" ]]; then
        if [[ -n "${positional[0]:-}" ]]; then
          out="${positional[0]}"
        else
          out="$REPO_ROOT/docs/screenshot-$view.png"
        fi
        [[ "$out" == *.png ]] || out="$out.png"
      fi
      mkdir -p "$(dirname "$out")"
      local args=("--view" "$view" "--locale" "$locale" "--out" "$out")
      if (( BUILD == 1 )); then
        echo "building Vite/Svelte frontend (npm run build) ..." >&2
        ( cd "$REPO_ROOT" && npm run build ) >&2
      fi
      if [[ ! -f "$REPO_ROOT/dist/index.html" ]]; then
        die "dist/index.html not found — run this script with --build (npm run build) first"
      fi
      "$PYTHON_BIN" "$HARNESS" one "${args[@]}" >&2 || rc=$?
      ;;
    *)
      usage
      ;;
  esac

  if (( rc == 0 )); then
    local frame fpath reason total=0 failed=0
    local -a check_list=()
    if [[ "$cmd" == "all" ]]; then
      check_list=("${FRAMES[@]}")
    elif [[ "$cmd" == "features" ]]; then
      check_list=("${FEATURE_FRAMES[@]}")
    else
      check_list=("$(basename "$out")")
    fi
    [[ "$cmd" == "one" ]] && outdir="$(dirname "$out")"
    [[ -n "$outdir" && ! -d "$outdir" ]] && outdir="$REPO_ROOT/docs"
    echo
    for frame in "${check_list[@]}"; do
      fpath="$outdir/$frame"
      total=$((total + 1))
      if reason=$(check_png "$fpath"); then
        printf '%-34s %8s  ok\n' "$frame" "$(human_size "$(wc -c < "$fpath" | tr -d '[:space:]')")"
      else
        printf '%-34s %8s  FAIL (%s)\n' "$frame" "-" "$reason"
        failed=$((failed + 1))
      fi
    done
    echo
    if (( failed > 0 )); then
      echo "$((total - failed))/$total captures ok." >&2
      exit 1
    fi
    echo "$total/$total captures ok."
    exit 0
  fi
  exit "$rc"
}

main "$@"
