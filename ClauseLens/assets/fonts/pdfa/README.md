# Embedded PDF/A fonts

These fonts are embedded into every PDF/A-2b dossier via `FontFile2`, because
PDF/A forbids the non-embedded Type1 base fonts that the earlier report used.

| File | Family | Source | License |
|---|---|---|---|
| `Inter-Variable.ttf` | Inter | google/fonts `ofl/inter` | SIL Open Font License 1.1 |
| `SourceSerif4-Variable.ttf` | Source Serif 4 | google/fonts `ofl/sourceserif4` | SIL Open Font License 1.1 |
| `IBMPlexMono-Regular.ttf` | IBM Plex Mono | google/fonts `ofl/ibmplexmono` | SIL Open Font License 1.1 |
| `sRGB-v4.icc` | sRGB ICC profile | saucecontrol/Compact-ICC-Profiles | CC0-1.0 |

The variable fonts are embedded at their default instance. Widths come from the
font's own `hmtx` table and the Unicode mapping from its `cmap`, so the text
layer and the visual layer stay consistent.

`sRGB-v4.icc` is attached as the PDF/A `OutputIntent` (`GTS_PDFA1`).

Validation with veraPDF is still an external step; it is not installed in this
repository and is not simulated.
