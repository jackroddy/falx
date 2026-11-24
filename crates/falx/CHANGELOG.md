# Changelog

All notable changes to this crate are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this crate adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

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
