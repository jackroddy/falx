# Changelog

All notable changes to this crate are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this crate adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- The viewer draws pages in the palette of `config.toml`. It reads the
  file from `$XDG_CONFIG_HOME/falx/`, or from `~/.config/falx/` when
  that variable is unset or empty. The `[palette]` table takes `paper`
  and `ink` as colours such as `"#1e1e2e"`, and `background` for the
  pane behind the pages. A key left out keeps its default of white
  paper, black ink or a grey background. Text the document colours
  keeps its colour, black included. The viewer reads the file once, at
  startup. It reports a file it cannot read or parse on stderr, then
  draws in the default palette.
- The viewer holds several documents, one to a tab under the toolbar.
  A tab shows its file's name, or "untitled" for a buffer with no name,
  with the full path in a tooltip. Each document keeps its own source,
  pages, error, scroll and zoom. The window title names the document
  shown. A click on a tab's close mark opens a dialog that asks whether
  to close it.
- `falx-gui` takes several files and opens each in a tab, with the last
  one shown.
- A `text` message for a file with no tab opens one, and a `text` for a
  file in a tab shows that tab. That document is the linked one.
  falx-gui sends `ok`, `error` and `goto` about the linked document
  alone, and draws the editor's cursor on it. With no editor linked,
  each tab follows its own file on disk.
- falx-gui sends `{"type":"open","path":"/a/c.falx"}` when you show a
  tab that the editor does not show. The neovim plugin then shows that
  file in the window of the linked buffer, with `:edit` when no buffer
  has it loaded, and moves the link there.

### Changed

- `:FalxView` in another buffer opens that buffer in a tab of its own.
  The viewer used to replace the document it showed.
- The error strip floats over the bottom of the window, so nothing
  moves when it appears or goes. It used to sit above the toolbar and
  push the toolbar, sidebar and pages down.
- The pages sidebar floats over the left edge of the pages. Opening it
  used to push the pages right and, at fit width, scale them down.
- The tab bar keeps its height while no document is open, so the first
  tab no longer pushes the pages down.

## [0.2.1] - 2026-11-28

### Added

- The viewer opens a document with a PDF figure and shows the figure as
  a grey box of its size. The page itself shows only in the PDF that
  `falx render` writes.

### Changed

- The viewer renders with `falx` 0.3.0, so documents show hyphenation,
  floats by their placement, two columns, column switches and
  `multicols`.

## [0.2.0] - 2026-11-28

### Added

- Open… and Pages are commands in una's command palette as well as
  buttons. The `[keys]` table of una's settings file can give them keys
  by their ids, `file.open` and `view.pages`. Open… is not a command
  while an editor is linked.
- A spinner in the toolbar turns while the document typesets or a page
  draws.
- A pinch on a touchpad zooms the pages about the middle of the pinch.
- The pages have a scroll bar down their right edge, and one along the
  bottom while the zoom makes them wider than the view. Dragging a bar
  scrolls the pages.
- A viewer started without `--stdio` listens on a socket at
  `$XDG_RUNTIME_DIR/falx/<pid>.sock`. An editor that connects speaks the
  same JSON lines as `--stdio`. While it is linked, the viewer draws the
  editor's text and stops checking the file. When it disconnects, the
  viewer stays open and checks the file again.
- An "Edit in neovim" command opens neovim on the viewer's file in a
  terminal, linked to the viewer over the socket. Inside decade the
  terminal is ghostty in a pane split beside the viewer. Elsewhere it
  comes from `xdg-terminal-exec`. The command shows in una's command
  palette. The `[keys]` table of una's settings file can give it a key
  by its id, `editor.open_neovim`. When it cannot
  run, the bar shows the reason. An editor may be linked already, the
  viewer may have no file, or it may run with `--stdio`. A terminal that
  fails to start shows its error in the bar too.
- The neovim plugin has `require("falx").connect(path)`, which links the
  buffer to a viewer's socket. With `FALX_SOCKET` set, `:FalxView` links
  to that viewer. `:FalxView` in the linked buffer drops the link and
  leaves the viewer open.
- With `FALX_GUI_TIMING=1` set, the viewer prints to stderr the time of
  each frame over 8 ms and the time each load and each page took on the
  threads. It also prints the size of each image of the pages it lays
  out for the view, and the time the layout took.
- A Pages button on the toolbar shows and hides a sidebar of small
  pages, with each page's number under it. A click on one scrolls the
  view to that page. The page that fills most of the view has the
  theme's selection colour behind it. The sidebar starts hidden.
- The viewer reads the `.bib` files that `\bibliography` names, next to
  the document, and sets citations and the reference list. A missing
  file is an error at the `\bibliography`.

### Changed

- The viewer builds on una 0.2.0 from crates.io.
- The image of the pages reaches a view above and below the view, and
  half a view to each side. A scroll pans across it, and lays the pages
  out again only when the view nears its edge. Before, every scroll laid
  out the pages again.
- The viewer draws its window with una in place of eframe and egui. Its
  colours and font come from una's theme and settings files.
- Zoom in, Zoom out and Fit width are commands on Ctrl+=, Ctrl+- and
  Ctrl+0. They show in una's command palette. The `[keys]` table of
  una's settings file can give them other keys by their ids,
  `view.zoom_in`, `view.zoom_out` and `view.fit_width`. Ctrl+Shift+= no
  longer zooms in.
- The zoom in the toolbar counts screen pixels for each page point. On
  a display scaled by 1.25, 100% shows a page at 0.8 of its old size.
- Open… shows una's file picker inside the window, in place of the
  desktop's file dialog. The window keeps drawing while the picker
  shows. The picker lists every file, where the dialog listed only
  `.falx` and `.tex` files.
- The wheel scrolls the pages, and Ctrl+wheel zooms them.
- The window draws no title bar of its own. A × at the right end of the toolbar
  closes the viewer after a dialog asks to confirm. Keep open or Escape
  cancels. A close request from the compositor, such as a keybinding,
  shows the same dialog.
- The viewer shows an error for a typed character in text that pdflatex
  cannot set, such as `α`. The message gives the command to write
  instead.

### Removed

- The dependency on `rfd`, which drew the open dialog.
- The dependency on `libc`. At the end of stdin, `falx-gui --stdio`
  closes its window through una. It used to end its process at once,
  because una ran no frame while the compositor hid the window.

### Fixed

- The window no longer freezes on each edit. A thread of its own loads
  the document, and the pages stay on screen until the new ones are
  ready. Three more threads draw the pages near the view. A page that
  an edit leaves drawing the same keeps its pixels, whatever happens to
  the source offsets above it. An image file that has not changed is
  not read or decoded again. On a 52-page paper an edit used to hold
  the window for about 140 ms. The window now only lays the finished
  pages into the view.
- The neovim plugin closes its view when the viewer exits, and reports
  a failed exit with its status and the last lines the viewer wrote to
  stderr. It used to miss the exit, and every cursor move then raised an
  error from the closed channel.
- The viewer draws only the pages in or near the view, and draws no
  page more than 8192 pixels on a side. It used to draw every page at
  the current zoom, which ran out of memory or past the texture limit on
  a long document zoomed in, and crashed.
- A zoom keeps the part of the page under the pointer in place, or the
  middle of the view for Ctrl+= and Ctrl+-. Before, the pages grew or
  shrank under a fixed scroll offset, so Ctrl+wheel seemed to scroll as
  well as zoom.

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
