# falx for neovim

Filetype detection for `.falx` files, tex syntax, and `:FalxView`, which opens
the falx viewer beside the buffer.

Install it with lazy.nvim from the `nvim` branch, which holds this directory
as released:

```lua
{ "jackroddy/falx", branch = "nvim", config = function() require("falx").setup({}) end }
```

To run the plugin from a checkout, point `dir` at this directory:

```lua
{ dir = "/path/to/falx/editors/nvim", config = function() require("falx").setup({}) end }
```

`:FalxView` starts `falx-gui --stdio` for the current buffer. Run in another
buffer, it moves the open viewer to that buffer, which opens in a tab of its
own. Click another tab in the viewer and neovim shows that tab's file. Run in
the buffer the viewer shows, it closes it. The viewer draws the buffer as you type. A click on a page
moves the cursor to the source of the text clicked. The cursor in the buffer
shows on the page as a translucent rectangle. An error in the source shows as
a diagnostic. `falx-gui` has to be on the path.

A viewer started on its own, as `falx-gui FILE`, listens on a socket. Its
"Edit in neovim" command, in una's command palette, opens neovim on the file in
a terminal and links that buffer to the viewer over the socket. Inside decade
the terminal is ghostty, split beside the viewer. Elsewhere it's whatever
`xdg-terminal-exec` starts. That neovim has the socket's path in
`FALX_SOCKET`, and `:FalxView` with `FALX_SOCKET` set links to that viewer, or
starts a viewer of its own when nothing listens on the socket. `:FalxView` in
the linked buffer drops the link and leaves the viewer open. You can also link
a buffer to a viewer yourself with `require("falx").connect(path)`.

`setup` takes these options:

| option | default | what it sets |
|---|---|---|
| `cmd` | `{ "falx-gui", "--stdio" }` | the viewer and its arguments |
| `render` | `"change"` | `"change"` draws as you type, `"save"` on each write |
| `debounce` | `150` | milliseconds of quiet before a change is sent |

## Tests

`tests/link.lua` checks the plugin's side of the link with a stand-in viewer.
`tests/socket.lua` checks the link over a socket, with a socket server in
neovim standing in for the viewer.
`tests/viewer.lua` runs the real viewer from `target/debug/falx-gui`. It opens
a window and needs a display. Run each from the repository root:

```sh
nvim --clean --headless -l editors/nvim/tests/link.lua
nvim --clean --headless -l editors/nvim/tests/socket.lua
cargo build -p falx-gui
nvim --clean --headless -l editors/nvim/tests/viewer.lua
```

A failed check prints `FAIL` and makes neovim exit with status 1.
