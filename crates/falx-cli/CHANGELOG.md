# Changelog

All notable changes to this crate are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this crate adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.3.0] - 2026-11-28

### Added

- `falx render` breaks the lines of a justified paragraph inside English
  words, with a hyphen.
- `falx render` no longer ends a page on the first line of a paragraph
  or starts one on its last.
- `falx render` places a figure or table by the letters `h`, `t`, `b`
  and `p` of its placement argument.
- `falx render` sets a document with the `twocolumn` class option in two
  columns, with the title, `figure*` and `table*` across both.
- `falx render` embeds a PDF figure in PDF output. PNG output draws it
  as a grey box of the figure's size.
- `falx render` starts a new page in two columns at `\twocolumn` and in
  one at `\onecolumn`, with the optional argument of `\twocolumn`
  across the top.
- `falx render` sets a `multicols` environment in balanced columns
  within the page, and `falx latex` writes it back with
  `\usepackage{multicol}`.

### Changed

- `falx latex` writes `\textwidth` and `\columnwidth` back by name,
  where it wrote `\linewidth`.
- `falx latex` writes back a float's placement argument, or none, where
  it wrote `[t]` on every figure and table.
- `falx render` sets the reference list with falx's own plain format
  and no longer follows the `.bst` file of the style. `plain` and
  `plainnat` sort by the first author's last name, the year and the
  title.
- `falx check` and `falx render` reject a character falx does not
  accept in any field of a cited entry that a style can print, whatever
  the style.
- `falx check` and `falx render` accept `\citet` under every
  bibliography style.
- A typed `"` stays a straight quote.
- `falx latex` loads natbib without `numbers`.

## [0.2.0] - 2026-11-28

### Added

- `falx check` and `falx render` read the `.bib` files that
  `\bibliography` names, next to the document, and set citations and the
  reference list. A missing file is an error at the `\bibliography`.
- `falx check` and `falx render` print a warning to stderr for a table
  wider than the text.

### Changed

- `falx latex` writes `\citep` for a `\cite` and loads natbib for any
  citation.
- `falx --help` says falx typesets documents in a LaTeX inspired
  syntax, not a strict subset of LaTeX.
- `falx check` and `falx render` reject a typed character in text that
  pdflatex cannot set, such as `α`. The message gives the command to
  write instead. In math, a typed character that a command sets, such
  as `α` or `→`, reads as that command.
- `falx latex` writes a typed character in math as its command.
- `falx latex` loads the packages its output uses and no others. A
  package the source loads that the output does not use is left out.
- `falx check` and `falx render` accept a command falx knows without
  the `\usepackage` that LaTeX needs for it.
- `falx latex` reads the `.bib` files that `\bibliography` names and
  resolves citations, as `falx check` does. A missing file, an unknown
  key and a refused character are errors. The output declares the
  Greek letters typed in cited entries.
- `falx check` and `falx render` reject a character in a printed field
  of a cited entry when they reject it in a paragraph. The message names
  the `.bib` file, line and column.

### Fixed

- `falx latex` loads natbib with `numbers`, so pdflatex sets numbered
  citations under `plainnat` and `unsrtnat` as falx does.

## [0.1.0] - 2026-11-24

### Added

- `falx latex <file>` writes the document as a LaTeX file, to `--out` or
  the input path with the extension `tex`.
- `falx check <file>` builds and lays out a document, and prints
  `path:line:column: message` to stderr and exits 1 on an error.
- `falx render <file>` writes a PDF, or with `--format png` or a `.png`
  `--out`, one PNG for each page at `--scale` pixels to the point.
