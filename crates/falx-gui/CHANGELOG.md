# Changelog

All notable changes to this crate are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this crate adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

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
