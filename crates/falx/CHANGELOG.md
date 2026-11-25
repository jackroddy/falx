# Changelog

All notable changes to this crate are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this crate adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Fixed

- A blank line between a heading and its first paragraph no longer
  indents that paragraph. LaTeX leaves it unindented either way.

### Added

- Citations. `\cite`, and with `\usepackage{natbib}` `\citep` and
  `\citet` with notes such as `\citep[see][p.~3]{key}`, are an
  `Inline::Cite`. `\bibliographystyle{plain|unsrt|plainnat|unsrtnat}`
  and `\bibliography{files}` make a `Block::Bibliography`.
  `Document::bibliographies` lists the `.bib` files, and the program
  passes their text to `cite::resolve`, which fills in the text of each
  citation and the cited entries, numbered by first citation (`unsrt`) or
  by author, year and title (`plain`). An unknown key is an error at the
  citation. The library reads no files.
- `bib::parse` reads BibTeX text into `bib::Entry` values, with
  `@string` macros, `#` joins, accents and errors at a line and column.
- `latex::Profile` has `natbib`. Without it `\citep` is written as
  `\cite` and `\citet` as `Author et al.~\cite{key}`.
- The reference list is set like `thebibliography` in the article class,
  with a starred "References" heading and hanging `[n]` entries in the
  form of BibTeX's `plain` style.
- Every `layout::Mark` carries `source`, the span of source it sets.
  Marks falx adds itself, such as page numbers, have an empty span.
- `layout::source_at` finds the source under a point on a page, and
  `layout::place_of` finds the page and rectangle where a source offset
  is drawn. `Mark::bounds` gives the rectangle a mark covers.
- `doc::Inline::Text` carries the span of the source it came from.
- `latex::write` writes a `Document` as a complete `.tex` file, and
  `latex::Profile` chooses the package form of the constructs that have
  one: `\eqref` with amsmath, and `\url` with url. Building the written
  file gives back the same document.
- `Document` keeps the packages the source loads. Each numbered
  `Block::Heading`, `Block::Equation` and `Block::Figure` has `labels`,
  the `\label` keys that name it. A `\ref` or `\eqref` stays an
  `Inline::Ref` that carries the number it resolved to.
- `\textasciitilde`, `\textasciicircum`, `\textless`, `\textgreater` and
  `\textbar` set the characters that have no plain form in text.

- `tabular` and `table` environments. A column spec reads `l`, `c`, `r`,
  `p{width}`, `|` and `@{}`. Cells are separated by `&` and rows by `\\`.
  The rules are `\hline` and, with booktabs, `\toprule`, `\midrule`,
  `\bottomrule` and `\cmidrule`. `\multicolumn` spans columns. `&` is
  still an error outside a `tabular`.
- `doc::Block::Table` is a `table` float and `doc::Block::Tabular` is a
  `tabular` outside one. A `table` numbers apart from figures and takes
  its caption above or below the `tabular`, as the source writes it.
  `latex::write` writes both.
- `layout` sets a table with LaTeX's `\tabcolsep`, `\arrayrulewidth` and
  booktabs rule widths and spaces. `layout::layout_with_warnings` also
  returns a `Warning` for each table wider than the text.

- Text colour with xcolor. `\textcolor{name}{text}` colours its text and
  `\color{name}` colours the rest of its group. `\definecolor` takes
  `HTML`, `rgb` and `RGB` and works in the preamble or the body. Names
  are xcolor's base colours and mixes such as `red!30!blue`. Math, rules
  and citations take the colour of the text around them.
- `colour::Colour`, `doc::Style::colour` and `layout::Mark::colour`. The
  PDF and raster renderers draw each mark in its colour.
  `doc::Inline::Math` carries the colour of its text.
- `latex::write` writes `\textcolor`, one for each run of one colour, and
  a `\definecolor` for each colour that is not an xcolor name. It loads
  xcolor only when a colour is used.
- Upright Greek from upgreek, `\upalpha` to `\upomega` and `\Upalpha`
  to `\Upomega`. falx rejects them without `\usepackage{upgreek}`.
- Typed Unicode Greek and symbols in math, such as `α`, `≤`, `×`, `→` and
  `∈`, read as the command they stand for. `latex::write` writes the
  command, so pdflatex reads the output.
- Math commands `\mathsf`, `\mathtt`, `\boldsymbol`, `\textrm`, `\textbf`,
  `\textit` and `\texttt` in text faces, `\bmod`, `\mod` and `\pmod`.
- `math::ascii_form` and `math::package`.
- `examples/colour.falx` shows colour, Greek and the new math fonts.
- Figures hold panels. `subfigure` from `\usepackage{subcaption}` and
  `minipage` take `[b]`, `[t]` or `[c]` and a width, and sit side by side
  in a row. A subfigure's `\caption` is set as "(a)", "(b)" under it, and
  a `\ref` to its `\label` reads `1a`. A panel holds text, a `tabular`,
  `\includegraphics` and `\centering`, and `\linewidth` in it is the
  panel's width. `\hfill`, `\hspace{length}`, `\quad` and `\qquad`
  between panels set the space, and a blank line or `\\` starts a new
  row. A row too wide for the line wraps.
- `\hspace{length}` in running text sets a fixed space. A length in em
  is an `Inline::Kern`, and any other is an `Inline::Skip`.
- `layout::layout_with_warnings` returns a `Warning` for an image wider
  than its line. The image still overflows on the right, as in LaTeX.
- `latex::write` writes panels, gaps and `\hspace`, and loads subcaption
  for a `subfigure`.
- `examples/figures.falx` shows two and three panels and a `minipage`
  with a table beside an image.

### Changed

- `layout::Mark` is a struct with `x`, `y`, `source` and a `kind`. The
  glyphs, rule or image it draws moved to `layout::Kind`.
- `doc::Inline::Math` holds a formula and its colour, and `layout::Mark`
  has a `colour`.
- `doc::Block::Figure` holds `rows` of `doc::Panel` in place of a flat
  list of `images`. `Panel::image` makes the panel of a plain image, and
  `Block::Image` is an image inside a panel.
- Images in a figure are separated by an interword space, as in LaTeX,
  where they were an em apart.

## [0.1.0] - 2026-11-24

### Added

- `lang::parse` reads a strict subset of LaTeX into a tree of nodes with
  byte spans. A command or environment outside `lang::COMMANDS` and
  `lang::ENVIRONMENTS` is an error with a line and column.
- `doc::build` turns a source file into a `Document` of headings,
  paragraphs, equations, figures, lists, quotes and a title block. It
  numbers sections, equations and figures, resolves `\ref` and `\eqref`,
  and rejects a command whose package the preamble does not load.
- `fonts` embeds New Computer Modern, `text::shape` shapes a run of text
  into positioned glyphs, and `math::layout` sets a formula over the
  OpenType MATH table, following TeXbook appendix G.
- `layout::layout` typesets a `Document` onto pages of marks: glyph runs,
  rules and images, in points on letter or A4 paper. It sets paragraphs
  with Knuth-Plass line breaking, keeps headings with the line after
  them, and moves a figure that does not fit to the top of the next
  page. Its dimensions follow LaTeX's `article` class.
- `image::Image` reads a PNG or JPEG file's format and size.
- `render::pdf` draws pages to a PDF with the fonts embedded as subsets, so
  text can be selected, and with PNG and JPEG figures. `render::raster`
  draws one page to an RGBA pixel buffer for a viewer.
- `Document::images` lists the images a document's figures embed.

### Fixed

- `\,` in text sets a thin space, a sixth of an em, in place of a full
  space that does not break. `\quad` and `\qquad` set one and two ems.
- A `\ref` number takes the style of the text around it.
