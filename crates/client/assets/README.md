# Client assets

## Inter-Regular.ttf

A subset of Inter 4.001 Regular (SIL Open Font License 1.1, see `Inter-LICENSE.txt`),
embedded into the wasm by `src/render/text.rs`. The full font is 411 KB; the subset is
201 KB (1300 code points). It keeps TrueType hinting (cosmic-text rasterizes hinted) and
the default shaping features (`kern`, `calt`, `ccmp`, `locl`, `mark`, `mkmk`, `frac`, ...).
Characters outside the subset render as the `.notdef` box.

Ranges: Basic Latin, Latin-1, Latin Extended-A/B, IPA, spacing modifiers, combining
diacritics, Latin Extended Additional, general punctuation, currency, letterlike,
number forms, arrows, math operators, misc technical, geometric shapes, misc symbols,
dingbats, Latin ligatures and U+FFFD. Greek and Cyrillic are not included.

To regenerate from the upstream `Inter-Regular.ttf` (sha256 `40d692fc…7c0c82`), with
fonttools (`pip install fonttools`):

```sh
pyftsubset Inter-Regular-full.ttf \
  --unicodes='U+0000-024F,U+0250-02FF,U+0300-036F,U+1E00-1EFF,U+2000-206F,U+20A0-20CF,U+2100-214F,U+2150-218F,U+2190-21FF,U+2200-22FF,U+2300-23FF,U+25A0-25FF,U+2600-26FF,U+2700-27BF,U+FB00-FB06,U+FFFD' \
  --notdef-outline --name-IDs='*' \
  --output-file=Inter-Regular.ttf
```

To add a script (e.g. Greek `U+0370-03FF`, Cyrillic `U+0400-04FF`), append its range;
Greek plus Cyrillic cost about 47 KB raw / 19 KB brotli.
