# Changelog

All notable changes to this crate are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this crate adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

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
