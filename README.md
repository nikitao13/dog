# dog

A tiny 3D spinning, barking, chonky mini dachshund that lives in your terminal.
Built in Rust with [ratatui](https://ratatui.rs) and SDF raymarching.

- **4 render modes:** Braille dot-field (`dots`), animated wave `signal` field, `blocks` (half-blocks), and classic `ascii`
- **7 color palettes:** `red`, `cyan`, `green`, `amber`, `pink`, `violet`, `white`
- **Barking animation:** double-woof with wagging tail, hopping body, flaring floppy ears, peeking tongue, and a compact `woof!` / `arf!`
- **Auto-scales:** works in a tiny corner pane or a full-screen terminal

## Install

### Homebrew (macOS)

```sh
brew install nikitao13/tap/dog
```

### Cargo (macOS, Linux, Windows)

```sh
cargo install --git https://github.com/nikitao13/dog
```

### Prebuilt binaries

Download the archive for your OS from the [Releases](https://github.com/nikitao13/dog/releases) page, extract it, and put `dog` somewhere on your `PATH` (e.g. `~/.local/bin` or `/usr/local/bin`).

## Usage

```sh
dog
```

### Controls

| Key | Action |
|---|---|
| `d` / `m` | Cycle render mode (`dots` → `signal` → `blocks` → `ascii`) |
| `↑` / `↓` | Cycle color palette |
| `←` / `→` | Adjust spin speed / reverse |
| `Space` | Pause / resume |
| `r` | Reset view & speed |
| `q` / `Esc` / `Ctrl+C` | Quit |

## Platform support

Works on **macOS**, **Linux**, and **Windows** in any terminal with Unicode Braille and 24-bit truecolor support (iTerm2, Terminal/Ghostty, Kitty, Alacritty, WezTerm, Windows Terminal, etc.).

## License

MIT
