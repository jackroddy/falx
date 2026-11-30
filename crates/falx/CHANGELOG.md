# Changelog

All notable changes to this crate are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this crate adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- A source may leave out `\documentclass` and `\begin{document}`.
  Without `\documentclass`, falx sets an article at 10pt on letter
  paper in one column. Without `\begin{document}`, the body starts at
  the first text or command that the preamble does not take.
- `colour::Palette` holds the `paper` and `ink` colours of a page. Its
  default is black ink on white paper.
- A preamble may define constants, each as a `const name = value` line
  or as `\newcommand{\name}{value}` with no argument count. falx reads
  the value at each use of `\name`, as text in text and as math in a
  formula. The space after a use stays. falx reports an error inside a
  value at its line and column in the definition, and gives the line
  and column of the use that read it. The LaTeX writer writes each
  constant as `\newcommand` and each use as `\name`.

### Changed

- `render::raster` takes a `Palette`. It fills the page with `paper`
  and draws each mark that has no colour of its own in `ink`.
  `render::pdf` draws black on white as before.
- The colour of `doc::Style`, `Inline::Math` and `layout::Mark` is an
  `Option<Colour>`, where `None` is the ink. A colour the source names
  stays `Some`, black included. `\textcolor{black}{x}` and plain `x`
  no longer build the same document.
- The LaTeX writer writes `\textcolor{black}` around text the source
  set in black. It used to leave black out.
- `lang::parse` returns a `lang::Tree`, which holds the nodes and the
  `lang::Constant`s the source defines. `lang::Node` has a `Constant`
  variant for a use, and `lang::Error` has a `used` field for an error
  inside a value.
- `doc::Document` has a `constants` field, and `doc::Inline` has a
  `Constant` variant for a use in text.
- `math::layout` and `math::layout_rows` take the table of constants.
  `math::Error` has a `constant` field for an error inside a value.

### Fixed

- A cited entry with a `crossref` field is an error at the field's
  line and column in its `.bib` file. falx used to ignore the field
  and print the entry as if it stood alone, where bibtex prints it in
  another form.
- The LaTeX writer loads `graphicx` in every document. Its driver sets
  the PDF page to the paper size, so pdflatex no longer sets a letter
  document without a figure on an A4 page.

## [0.3.0] - 2026-11-28

### Added

- A justified paragraph breaks lines at the hyphen points of English
  words, which the `hypher` crate finds, and draws a hyphen at the
  break. Every hyphen point costs the same. Ragged and centred lines,
  typewriter text and words with a character other than a letter inside
  them do not hyphenate.
- A page no longer ends on the first line of a paragraph or starts on
  its last. The page breaks earlier, before the whole paragraph if it
  must, unless that would leave the page empty.
- `Block::Figure` and `Block::Table` keep the placement argument as a
  `doc::Placement`, with the letters `h`, `t`, `b`, `p` and `!`. Any
  other letter is an error. Layout sets a float here if the placement
  has `h` and it fits, at the foot of the page if it has `b` and fits,
  and otherwise at the top of the next page. A float with no placement
  goes here if it fits. A float never goes before one that waits for
  the next page.
- The `twocolumn` class option sets `Document::columns` to 2, and the
  LaTeX writer writes it back. The text block is then the paper width
  less 72pt on each side, in two columns with a 10pt gap. Layout fills
  the left column, then the right. A float that does not fit waits for
  the next column, and the widow and orphan rule holds in each column.
  The columns do not stretch to the foot of the page, and the last page
  is not balanced.
- `figure*` and `table*` set `spanning` on `Block::Figure` and
  `Block::Table`, and the writer writes them back. In two columns, they
  and the `\maketitle` block span both columns at the top of a page.
  The title stays on the page it starts, and a spanning float goes to
  the top of the next page. In one column they are plain floats.
- `doc::Width` has `Column` for `\columnwidth` and `Text` for
  `\textwidth`. In two columns `\textwidth` is the whole text block,
  and `\columnwidth` and `\linewidth` are a column. Inside a spanning
  float `\linewidth` is the whole text block.
- A figure can embed a PDF file. falx sets its first page at the size
  of the page's crop box, with width and height swapped when `/Rotate`
  turns the page a quarter turn. `render::pdf` embeds the page as a form
  XObject, so its text and curves stay vectors.
  `image::Format` has a `Pdf` variant.
- `render::raster` draws a PDF figure as a grey box of the figure's
  size.
- `\twocolumn[...]` and `\onecolumn` read as `Block::SwitchColumns`,
  and the LaTeX writer writes them back. Each starts a new page in the
  other column count. The text block keeps its width, and the columns
  split it. The optional argument of `\twocolumn` is set across the
  text block at the top of that page and may not hold a float. Floats
  that wait go out first, in the columns left on the current page and
  then on pages of their own.
- The reader accepts `\usepackage{multicol}` and
  `\begin{multicols}{n}[preface]`, read as `Block::Multicols` with n
  from 2 to 10. The LaTeX writer writes it back and loads `multicol`.
  Layout sets the preface across the current column and the content in
  n columns below it, with 12pt above and below. The columns split the
  lines so that they end at about the same height. When the lines do
  not fit, the columns fill to the foot of the page and the rest goes
  on in the next column or page. A line may end a column wherever it
  falls, so the widow and orphan rule does not hold inside. A
  `figure*` or `table*` inside goes on after the columns, as wide as
  the text block. A plain `figure` or `table`, `\newpage` and
  `\clearpage` inside are errors, and so is a `multicols` below the
  top level.

### Changed

- `Block::PageBreak` is split into `Block::NewPage` and
  `Block::ClearPage`. In two columns `\newpage` ends the column and
  `\clearpage` ends the page. In one column both end the page. The
  LaTeX writer writes each back by its name.
- The reader no longer reads `\textwidth` and `\columnwidth` as
  `\linewidth`, and the LaTeX writer writes each back by its own name.
- The LaTeX writer writes back a float's placement, or none, where it
  wrote `[t]` on every figure and table.
- `cite::resolve` checks the characters of a cited entry and declares
  its Greek letters in a fixed list of fields that any of the four
  styles can print, whatever the style. A typed character falx does
  not accept in such a field, such as a `url` under `plain`, is now an
  error. `Bibitem::url` is true when the entry has a `url` or a `doi`.
- The reference list no longer follows the `.bst` files. Each entry
  reads: authors, title, venue or publisher, volume(number), pages,
  date, then the url and the note. `plain` and `plainnat` sort by the
  first author's last name, the year and the title. `unsrt` and
  `unsrtnat` keep the order of first citation. bibtex's list in
  pdflatex differs from falx's.
- A name in a `.bib` file is "Last, First" or "First Last", where the
  last name is the last word. falx no longer reads bibtex's von and Jr
  parts, so "Vincent van Gogh" sorts under "Gogh". Write "van Gogh,
  Vincent" to keep "van" in the last name.
- `\citet` works under every bibliography style, and under none. falx
  sets the authors' names itself. Under `plain` and `unsrt`, pdflatex
  sets the LaTeX writer's `\citet` as "(author?)".
- The reader accepts `square` for `natbib`. It accepts a package option
  when falx already sets the page as the option asks, and refuses the
  others.
- A typed `"` stays a straight quote in text and in a `.bib` field.
  Before, falx set it as a closing quote outside typewriter text.
- Sentence case in a reference list keeps the first letter and the
  text in braces, and lowers every other letter. It no longer keeps a
  letter after a colon. It lowers letters outside ASCII and keeps a
  braced accent such as `{\'E}`.
- `latex::write` loads `natbib` without `numbers`. Under `plainnat`
  and `unsrtnat`, pdflatex sets the citations as author and year.

## [0.2.0] - 2026-11-28

### Added

- `Document::same_as`, true when two documents are the same document.
  It ignores byte spans. It compares each formula trimmed and
  with its typed characters as commands. `Document::normalised` returns
  the form it compares.
- The reader accepts a package option when pdflatex sets the page with
  it as falx does. The options are `numbers` for `natbib`, `reqno` for
  `amsmath`, `rgb` for `xcolor`, and `hidelinks`, `pdfusetitle`,
  `unicode` and `breaklinks` for `hyperref`. The reader refuses any
  other option with an error that names the option and the package.
  The LaTeX writer writes no options.
- The reader accepts in text the typed Greek letters that it reads in a
  formula as commands, such as `α` for `\alpha`. This holds in a
  paragraph, a caption, `\text` in math and a citation note. falx sets
  them in the text faces. The LaTeX writer leaves each letter as typed.
  It loads `upgreek` and declares each letter it writes in text, as in
  `\DeclareUnicodeCharacter{03B1}{\ensuremath{\upalpha}}`. The
  reader accepts a `\DeclareUnicodeCharacter` in the preamble only in
  that form, for one of these letters. `math::upgreek` gives a letter's
  upgreek command.
- `layout::Page::draws_like` tells whether two pages draw the same,
  ignoring the source spans of their marks. `layout::Kind` implements
  `PartialEq`.
- Math environments inside any formula: `array` with `l`, `c`, `r` and
  `|` columns, `matrix`, `pmatrix`, `bmatrix`, `Bmatrix`, `vmatrix`,
  `Vmatrix`, `cases`, `aligned`, `split` and `gathered`, with `&` between
  cells and `\\` between rows. An array is centered on the math axis and
  set with `\arraycolsep` of 5pt. The brace of `cases` and the
  delimiters of the matrices grow to the content.
  `math::Nucleus::Array` holds one.
- `align`, `align*`, `gather` and `gather*` displays. A row of an
  `align` is pairs of right and left aligned columns, and the pairs
  share the free space of the line as amsmath's do. Each row is numbered
  unless it says `\nonumber` or `\notag`, and has its own `\label`. A
  `gather` row is centered. The rows are one block that does not break
  across pages. They are a `Block::Align` of `AlignRow` values, each with
  its formula, its number and its labels. `\eqref` resolves to the row's
  number, and `latex::write` writes the same environment back, starred
  when no row is numbered.
- `math::layout_rows` sets the rows of an `align` or `gather` and gives
  the baseline of each, and `math::baseline_skip` is the `\baselineskip`
  of a type size.
- `\mathop{...}`, with `\limits` and `\nolimits`, `\operatorname*`,
  which puts its limits below in display style, `\mkern` in `mu`,
  `\ensuremath` in text and in math, and `\begingroup` with `\endgroup`
  in math.
- `\limits` now stacks the scripts of an operator in text style too, as
  TeX does. `math::Limits` replaces the `limits` flag of an atom.
- Citations. `\cite`, `\citep` and `\citet` with notes such as `\citep[see][p.~3]{key}`, are an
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
  to `\Upomega`.
- Math commands `\mathsf`, `\mathtt`, `\boldsymbol`, `\textrm`, `\textbf`,
  `\textit` and `\texttt` in text faces, `\bmod`, `\mod` and `\pmod`.
- `math::package`, `math::command_for` and `math::typed_message`.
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

- `\today` and the date `\maketitle` sets when there is no `\date`
  build words and spaces, as typed text does. They built one text with
  its spaces inside.
- `\citet` is an error unless `\bibliographystyle` names `plainnat` or
  `unsrtnat`. Under `plain` and `unsrt`, pdflatex sets it as
  "(author?) [1]". The citations example uses `plainnat`.
- The LaTeX writer writes a length in `bp` with all the digits it needs
  to read back unchanged. It used to round to three decimals.
- The reader takes a length in `bp` as exactly that many PDF points.
- `cite::resolve` refuses a character in a field that the reference list
  prints for a cited entry when the reader refuses it in a paragraph.
  The error is at the `\bibliography` and names the `.bib` file, line
  and column. Uncited entries and fields the list does not print, such
  as `doi` and `abstract`, go unchecked.
- `bib::Entry::fields` holds `bib::Field` values in place of name and
  value pairs. A `Field` records where each piece of its value starts in
  the `.bib` file. `doc::Bibitem` has a new field, `greek`.
- The error for a typed character falx does not accept in text reads
  "falx does not accept a typed `α` in text" and no longer names pdflatex.
- `CiteKind` has two variants, `Paren` and `Text`, in place of `Cite`,
  `Citep` and `Citet`. `Paren` is read from `\cite` and `\citep`, which
  set the same text. `Text` is read from `\citet`. The LaTeX writer with
  natbib writes `\citep` for a `\cite` and always loads natbib when the
  document has a citation.
- The crate description says falx reads a LaTeX inspired syntax, not a
  strict subset of LaTeX. The reader accepts files that pdflatex rejects.
- falx rejects a typed character in text that pdflatex cannot set. In
  text, falx reads the accented Latin letters, quotes, dashes and other
  symbols that pdflatex sets with its default encodings. Any other
  character in text is an error at its line and column. Where a command
  sets the character, the message gives it, such as `$\alpha$` for `α`.
- In math, falx reads a typed character that a command sets, such as
  `α`, `≤` or `→`, as that command. `latex::write` writes the command,
  so pdflatex reads the output. Any other non-ASCII character in math
  is an error.
- The error for a typed `−` in math says that falx has no command
  for it. It no longer names pdflatex.
- `render::raster` draws each glyph once per size, colour and quarter
  pixel and copies it after, and an `image::Image` decodes its pixels on
  first use and keeps them. A text page draws about twice as fast, and a
  page with a figure up to five times as fast.
- `layout::Mark` is a struct with `x`, `y`, `source` and a `kind`. The
  glyphs, rule or image it draws moved to `layout::Kind`.
- `doc::Inline::Math` holds a formula and its colour, and `layout::Mark`
  has a `colour`.
- `doc::Block::Figure` holds `rows` of `doc::Panel` in place of a flat
  list of `images`. `Panel::image` makes the panel of a plain image, and
  `Block::Image` is an image inside a panel.
- `latex::write` loads the packages its output uses and no others. It
  no longer copies the packages the source loads. A formula loads the
  package of each command and environment in it. `\mathbb` loads
  amssymb, and `\text`, `\operatorname`, `\boldsymbol` and the other
  amsmath commands load amsmath.
- falx reads every command and environment it knows without the
  `\usepackage` that LaTeX needs for it, such as `\textcolor` without
  xcolor or `\citep` without natbib. `\usepackage` still accepts only
  the packages falx knows.

### Removed

- `PartialEq` on `Document`. Use `Document::same_as`.
- `latex::Profile`. `latex::write` takes the document alone and writes
  the package form: `\eqref`, `\url`, `\citep` and `\citet`.
- `doc::Document::packages` and `doc::Citation::needs_natbib`. A
  document no longer records the `\usepackage` names of its source, so
  two sources that differ only in their preamble build equal documents.
  `doc::build` still rejects a package falx does not implement.
- The `package` field of `lang::Signature` and
  `lang::EnvironmentSignature`.

### Fixed

- `latex::write` loads natbib with `numbers`, so pdflatex sets numbered
  citations under `plainnat` and `unsrtnat` as falx does. It set them
  author-year before.
- Text after floats that fill the top of a page goes to the next page.
  It used to be set below the text block, over the page number.
- A blank line between a heading and its first paragraph no longer
  indents that paragraph. LaTeX leaves it unindented either way.
- In a formula, the reader accepts the typed characters of a paragraph,
  such as `é` and `·`, inside `\text`, `\textrm`, `\textbf`, `\textit`
  and `\texttt`. The LaTeX writer leaves them as typed.
- The reader refuses in a citation note the typed characters it refuses
  in a paragraph. pdflatex could not compile a note with `&`, `#`, `^` or
  `_`. A `%` there started a comment.
- The LaTeX writer declares each Greek letter typed in a printed field
  of a cited entry. pdflatex used to stop on such a letter once bibtex
  copied it into the `.bbl`.
- The reader refuses a typed `―` (U+2015), `⁎`, `◯`, `⟨`, `⟩`, `〈`
  (U+2329) or `〉` (U+232A) in text. falx's text faces have no glyph for
  them, so falx accepted them and could not draw them.
- A sentence-case bibliography style lowercases only ASCII letters in a
  title, as bibtex does. A typed `Ω` used to become `ω`.
- The reference list gives each author's given names in full and a
  `Jr` part after the last name, as `plain`, `unsrt`, `plainnat` and
  `unsrtnat` do: "Temple F Smith". It used to give initials, "T. F.
  Smith", and drop the `Jr`.
- The reference list puts ", editor" or ", editors" after the names of
  a book that has editors and no author, as the four styles do.
- The reference list sets a book's `edition` in lower case after the
  publisher or address, "second edition", as the four styles do. At the
  start of a sentence it sets the edition in sentence case. falx used to
  print the field as typed.
- The reference list sets a `phdthesis` title in italic with its case as
  typed, as the four styles do. falx used to set it upright in sentence
  case.
- Under `plain` and `unsrt` the reference list prints no `url` for a
  `misc` entry, as those styles do. `plainnat` and `unsrtnat` still
  print it. `cite::resolve` checks the `url` of a cited `misc` entry
  only under the styles that print it.
- Under `plainnat` and `unsrtnat` the reference list prints an entry's
  `isbn`, `issn`, `doi` and `url` in the entry types where those styles
  print them, as "ISBN …", "ISSN …", "doi: …" and "URL …". It used to
  print only a `misc` entry's `url`. `cite::resolve` checks these
  fields, and the LaTeX writer declares the Greek letters typed in them.
- The reference list sets "Master’s thesis" with a curly apostrophe, as
  pdflatex does.
- Images in a figure are separated by an interword space, as in LaTeX,
  where they were an em apart.
- The date that `\today` sets breaks across lines between its words, as
  other text does. So does the date `\maketitle` sets without a `\date`.
  Each used to stay on one line.
- The LaTeX writer loads `url` when a cited entry prints a `url` or a
  `doi`. pdflatex used to stop at an `_` in either with "Missing $
  inserted". A new field of `doc::Bibitem`, `url`, records whether the
  entry prints one.
- The reference list sets `inbook`, `incollection`, `manual`,
  `proceedings`, `techreport`, `unpublished`, `misc` and unknown entry
  types as the four styles set them. falx now prints an `inbook`'s
  pages and chapter, the `volume`, `series` and `number` of a book an
  entry is part of, a `manual`'s organization, and the editors of a
  `proceedings` or of an `incollection`'s book. A `techreport` reads
  "Technical report" or its `type`. Each piece follows the styles'
  order and punctuation, as in "In Big Book. Pub, 2005." and "Title,
  2014.". A `misc` entry no longer prints a `journal` or a `publisher`,
  which the styles leave out.
- The reference list curls quotes typed in a `.bib` field, as pdflatex
  does. `` ` `` and `'` become ‘ and ’, and two of each become “ and ”.
  A `url` or `doi` keeps its quotes and its `--` as typed, where falx
  used to set the `--` as a dash.
- A typed `"` is a closing quote, ”, in text and in a `.bib` field, as
  pdflatex sets it. It used to stay straight. Inside `\texttt` it stays
  straight, as in pdflatex.
- The reference list is in the order that `plain.bst` and
  `plainnat.bst` give it. Under `plain`, an entry with no author sorts
  by its editors, its organization or its `key`, whichever the style
  uses for its type. falx used to sort such an entry by an empty name.
  Under `plainnat`, entries sort by names, year and citation key. falx
  used to sort them by names, year and title. A list of three or more
  names sorts after a shorter list that starts with the same name.
- falx splits a name into given names, a "von" part and a last name as
  bibtex does. `\citet` names "Jean de La Fontaine" as "de La
  Fontaine", as natbib does. falx used to give "Fontaine".
- The reference list follows the entry functions of the four styles for
  every entry type. An `article`, `inproceedings`, `booklet`,
  `mastersthesis` or `phdthesis` with no author prints no names. falx
  used to print the editors there.
- An `inproceedings` or `conference` names its editors after "In", as
  in "In Ann Smith, editor, Big Book". It prints `volume`, `series` and
  `number`, and starts a new sentence before `organization` and
  `publisher`.
- A `book` prints its `volume`, `series` and `number`.
- A `booklet` prints its `address`. It no longer prints a `publisher`,
  a `journal` or a volume, which the styles leave out.
- `pages` reads "pages" when it holds a `-`, a `,` or a `+`, and a
  single `-` in it becomes a dash. An `article` with `pages` and no
  `volume` or `number` reads "pages 7–9", as the styles set it.
- Under `plainnat` and `unsrtnat`, an entry with no author prints its
  `key` in place of the names, and an `article` prints its `eid`. When
  two entries share natbib's label, an empty date still prints its
  comma and period, as in "Same, .".
- The reference list no longer reads a `date` field when `year` is
  missing. The four styles read only `year`.
- A sentence-case title keeps the case of a letter after a colon only
  when white space separates the two, as bibtex does. It lowers an
  accented letter written as `\'E` or `{\'E}` anywhere but at the
  start. An `edition` in mid-sentence is lower case after a colon too,
  as in "second: revised edition".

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
