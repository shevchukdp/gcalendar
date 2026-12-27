# Inter Font for gcalendar

## Licensing
Inter is an OFL-licensed font by Rasmus Andersson (rsms).
- Repository: https://github.com/rsms/inter
- License: SIL Open Font License 1.1 (full text: `OFL.txt` in this directory)

## Bundled file
- `Inter-Regular.ttf` — Inter v4.1 static Regular (411,640 bytes, TTF).
  Source: https://github.com/rsms/inter/releases/tag/v4.1
  (`extras/ttf/Inter-Regular.ttf` from the release zip).

The file is compiled into the binary at build time via `include_bytes!`
(see `install_fonts` in `src/ui.rs`): Inter becomes the proportional
family on every platform, while the bundled Hack stays first in the
monospace family so tabular-figure numeral columns (time gutters,
countdowns, the 0.27.0 agenda date badges) keep aligned digits.

No runtime file access, no network, no OS font dependency.
