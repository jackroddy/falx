# falx for neovim

Filetype detection for `.falx` files, tex syntax, and `:FalxView`, which opens
the falx viewer beside the buffer.

Add this directory to neovim's runtime path, for example with lazy.nvim:

```lua
{ dir = "/path/to/falx/editors/nvim", config = function() require("falx").setup({}) end }
```

`:FalxView` starts `falx-gui --stdio` for the current buffer. Run in another
buffer, it moves the open viewer to that buffer. Run in the buffer the viewer
shows, it closes it. The viewer draws the buffer as you type. A click on a page
moves the cursor to the source of the text clicked. The cursor in the buffer
shows on the page as a translucent rectangle. An error in the source shows as
a diagnostic. `falx-gui` has to be on the path.

`setup` takes these options:

| option | default | what it sets |
|---|---|---|
| `cmd` | `{ "falx-gui", "--stdio" }` | the viewer and its arguments |
| `render` | `"change"` | `"change"` draws as you type, `"save"` on each write |
| `debounce` | `150` | milliseconds of quiet before a change is sent |

## Tests

`tests/link.lua` checks the plugin's side of the link with a stand-in viewer.
`tests/viewer.lua` runs the real viewer from `target/debug/falx-gui`. It opens
a window and needs a display. Run each from the repository root:

```sh
nvim --clean --headless -l editors/nvim/tests/link.lua
cargo build -p falx-gui
nvim --clean --headless -l editors/nvim/tests/viewer.lua
```

A failed check prints `FAIL` and makes neovim exit with status 1.
