# falx

falx is almost latex. It reads a document written in a LaTeX inspired syntax
and typesets it to PDF. It is a cargo workspace of three crates under
`crates/`. `falx` is the library. `falx-cli` builds the `falx` command, which
checks and renders files. `falx-gui` builds `falx-gui`, a viewer that redraws a
document when its file is saved.

Work and facts live in foam, not here. `foam ready` lists what is open, and
`foam memories` lists what earlier sessions found. This file holds the rules.

## The language

falx has two syntaxes and one document. falx reads either syntax into a
`doc::Document` and writes a `Document` out in either.

```text
falx syntax <--> Document <--> LaTeX syntax
                    |
                    v
                  render
```

A user can take a source from either syntax to the other at any time.
falx accepts only the LaTeX that has a meaning in `Document`. falx syntax
began as a subset of LaTeX because that was convenient. It moves away from
LaTeX one design decision at a time. Each decision changes falx syntax and
leaves LaTeX syntax as it is.

Two sources are the same document when the `Document`s they build pass
`Document::same_as`.

The core rule is that the LaTeX writer's output compiles with `pdflatex`. The
writer is the only code that reads which LaTeX package a command needs. The
table for math commands sits in `math`, beside the command tables. The
writer's output loads every package it uses. One trip through a writer may
change a source's bytes. A second trip reproduces the first byte for byte.

falx renders each construct in a way we pick as reasonable. Matching how
LaTeX renders a document is an explicit non-goal, also for LaTeX that falx
wrote. A difference from pdflatex's output is not a bug. pdflatex checks only
that the writer's output compiles.

falx keeps the math syntax, structure commands such as `\section` and `\label`,
and paragraph line breaking from LaTeX. It drops the rest. There is no macro
expansion language, no catcodes, no package system and no second compile pass
for references.

The LaTeX reader takes a fixed set of commands and environments, and `doc`
gives each one its meaning. A command falx does not know is an error with a
line and column, never something to skip. A skipped command would drop part
of the source from the document without a word.

The LaTeX reader accepts `\usepackage` for the packages falx knows and
requires none of them. A package falx does not know is an error.

LaTeX spellings that falx sets the same way collapse into one value in
`Document`, and the writer picks the LaTeX spelling. Collapse them without
asking. Ask first when the spellings differ in a mode falx may support later,
such as `\cite` in natbib's author-year mode.

A character typed as text is accepted in every place that takes text: a
paragraph, a caption, `\text` inside math, and the rest.

In math, falx accepts typed Unicode that it has a command for, such as Greek
letters. The LaTeX writer writes each one as its command.

Never install LaTeX on the host. Anything that runs `pdflatex`, such as a
check of the examples, runs it in a container under rootless Podman.

## Layers

- `lang` turns source text into a syntax tree. Every node carries its byte
  span, and every error names a line and column.
- `doc` turns the tree into a document. It gives commands their meaning,
  numbers sections, equations and figures, and resolves references.
- `text`, `math` and `fonts` shape text and lay out formulas. They know
  nothing about documents. Another program can use them to set a label or a
  formula.
- `layout` breaks paragraphs into lines and lines into pages.
- `render` draws pages to PDF, or to an image for the viewer.

`lang`, `doc` and `layout` never touch a file or a screen, so they carry the
unit tests.

The `falx` crate is a library. `falx-cli` and `falx-gui` are programs built on
it. The library takes values and returns values. Code that reads a file,
writes to disk or opens a window goes in a program crate, never in `falx`. A
figure's image bytes reach the library from the program that read them.

The library has no GUI dependencies.

## Running falx

`scripts/launch` builds falx if its source changed, then runs it. Linked as
`falx` or `falx-gui`, it runs the release build. Linked as `falx-dev` or
`falx-gui-dev`, it runs the debug build.

`editors/nvim/` is the neovim plugin. `:FalxView` runs `falx-gui --stdio`,
which typesets the text neovim sends as JSON lines on stdin. It answers on
stdout with `ok`, `error` or `goto`. A click on a page moves the cursor to
the source of the text. The cursor shows on the page as a rectangle. The
plugin finds `falx-gui` on the path. `editors/nvim/README.md` lists the
commands that run its tests. `tests/link.lua` runs headless.

`scripts/pdflatex` compiles LaTeX files with pdflatex in a Podman
container. It checks that LaTeX accepts what `falx latex` writes.
`FALX_PDFLATEX=1 cargo test -p falx --test pdflatex` writes every
example with `latex::write` and runs the script on the output. Without
that variable the test passes without starting Podman. The script
builds its image from `scripts/latex/Containerfile` the first time.
That build needs the network.

## The viewer

Only the user moves the pages in `falx-gui`. Scrolling, zooming,
resizing the window and switching tabs move them. Nothing else does.
A strip, bar or panel that comes and goes floats over the pages and
takes no room from them.

## Branches

All working changes go on `dev`. Do not open a feature branch unless the user
asks for one.

`main` carries releases and nothing else.

`nvim` holds `editors/nvim/` from `main` at its root, so lazy.nvim can
install the plugin. `scripts/push-release` writes it. Never commit to it by
hand.

## Releases

Each crate follows [semantic versioning](https://semver.org/spec/v2.0.0.html)
on its own. While a crate is below 1.0, a breaking change takes the minor
number. A change moves only the version of the crate it changes.

Tag every release, annotated, as `<crate>-vMAJOR.MINOR.PATCH`, on the commit
that was published.

Push a release with `scripts/push-release`, never with a plain `git push`.
The script pushes `main`, its tags and `nvim` in one atomic push.

## Formatting

`rustfmt` is the format. Run `cargo fmt -p falx -p falx-cli -p falx-gui`
before committing. `--all` also formats `../una`, a path dependency of
`falx-gui`.

## Changelog

Each crate keeps a `CHANGELOG.md` in its own directory, following
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Anything that changes
what a user of that crate sees goes under `[Unreleased]` in the commit that
changes it.

Entries go under the Keep a Changelog headings. Within a release or
`[Unreleased]`, the headings come in this order.

- `### Added`
- `### Changed`
- `### Deprecated`
- `### Removed`
- `### Fixed`
- `### Security`

Each heading appears at most once. A heading with no entry is left out.
A bug fix goes under `### Fixed`, never under `### Changed`. An entry
that holds both a design change and a fix becomes two entries. The fix
goes under `### Fixed`.

## Temporary files

Scratch goes in `tmp-claude/` at the root, one directory per task, and never
into git.
