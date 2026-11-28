# falx

> **<u>f</u>alx is <u>a</u>lmost <u>l</u>ate<u>x</u>**

## about

`falx` typesets documents written in a strict subset of LaTeX. It reads a file
into a document, then renders the document to PDF or writes it back as LaTeX
that `pdflatex` compiles. falx keeps LaTeX's math syntax and its structure
commands. It leaves out user macros, catcodes, the package system and repeated
compiles.

It is early. The first version will cover sections, paragraphs, math and
figures.

## usage

```sh
falx check paper.falx
falx render paper.falx
falx latex paper.falx
falx-gui paper.falx
```

`render` writes `paper.pdf` next to the source unless `--out` names another
path. `latex` writes `paper.tex` the same way.

## crates

| crate | what it holds |
|---|---|
| `falx` | the library: language, document model, typesetting and PDF output |
| `falx-cli` | the `falx` command |
| `falx-gui` | the viewer: a document's pages, redrawn when its file is saved |

## license

MIT or Apache-2.0, at your option. The bundled fonts keep their own licenses,
next to the font files.
