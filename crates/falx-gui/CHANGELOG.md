# Changelog

All notable changes to this crate are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this crate adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Fixed

- The window no longer freezes on each edit. A thread of its own loads
  the document, and the pages stay on screen until the new ones are
  ready. Three more threads draw the pages near the view. A page that
  an edit leaves drawing the same keeps its texture, in the column and
  in the sidebar, whatever happens to the source offsets above it. An
  image file that has not changed is not read or decoded again. On a
  52-page paper an edit used to hold the window for about 140 ms. The
  window now only uploads the finished pages.
- The neovim plugin closes its view when the viewer exits, and reports
  a failed exit with its status and the last lines the viewer wrote to
  stderr. It used to miss the exit, and every cursor move then raised an
  error from the closed channel.
- The viewer draws only the pages in or near the view, and caps each
  page at the largest texture the GPU takes. It used to draw every page
  at the current zoom, which ran out of memory or past the texture limit
  on a long document zoomed in, and crashed.

### Added

- `FALX_GUI_TIMING=1` prints to stderr the time of each frame over 8 ms,
  and the time each load and each page took on the threads.
- A Pages button on the toolbar shows and hides a sidebar of small
  pages. A click on one scrolls the view to that page, and the page
  that fills most of the view has an outline. The sidebar starts
  hidden.

### Changed

- A zoom keeps the part of the page under the pointer in place, or the
  middle of the view for Ctrl+= and Ctrl+-. Before, the pages grew or
  shrank under a fixed scroll offset, so Ctrl+wheel seemed to scroll as
  well as zoom.
- The window draws no title bar. A × at the right end of the toolbar
  closes the viewer after a dialog asks to confirm. A click outside the
  dialog cancels.

### Added

- The viewer reads the `.bib` files that `\bibliography` names, next to
  the document, and sets citations and the reference list. A missing
  file is an error at the `\bibliography`.

## [0.1.0] - 2026-11-24

### Added

- `falx-gui [file]` shows the pages of a document, stacked on a grey
  background, and draws them again when the file is saved. The scroll
  position stays across a redraw.
- An error in the document shows as `line:column: message` in a red bar
  above the last pages that drew.
- Ctrl+scroll, Ctrl+= and Ctrl+- zoom the pages, and Ctrl+0 fits them to the
  window width, which is the default. Pages are drawn again at the new zoom
  so text stays sharp.
- Without a file, or with the Open button, a dialog picks the file.
- `falx-gui --stdio` typesets the source an editor sends as JSON lines on
  stdin, and answers `ok`, `error` with an offset, or `goto` on stdout. It
  closes when stdin closes. The neovim plugin in `editors/nvim/` drives it.
- A click on a page sends the byte offset of the text clicked as `goto`. In
  a window opened on a file, the bar names the line instead.
- The place of the editor's cursor shows on the page as a translucent
  rectangle.
