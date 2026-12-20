# dog

A tiny 3D spinning, barking, chonky mini dachshund that lives in your terminal.
Built in Rust with [ratatui](https://ratatui.rs) and SDF raymarching.

![dog spinning and barking in the terminal](assets/dog.gif)

- **4 render modes:** Braille dot-field (`dots`), animated wave `signal` field, `blocks` (half-blocks), and classic `ascii`
- **13 color palettes:** 8 cohesive jewel-toned standards (`coral`, `saffron`, `matcha`, `lagoon`, `cobalt`, `orchid`, `sakura`, `frost`) plus 5 wildcard effects: flowing gradients (`aurora`, `vapor`), a luminance heatmap (`thermal`), iridescent pastel (`soap`), and moving metallic sheen (`chrome`)
- **Barking animation:** double-woof with wagging tail, hopping body, flaring floppy ears, peeking tongue, and a compact `woof!` / `arf!`
- **Auto-scales:** works in a tiny corner pane or a full-screen terminal

## Install

### Homebrew (macOS)

```sh
brew install nikitao13/tap/dog
```

### Cargo (macOS, Linux, Windows — recommended source install)

```sh
cargo install --git https://github.com/nikitao13/dog
```

Building from source avoids downloading prebuilt binaries and automatically puts `dog` on your `PATH`. It only depends on `crossterm` and `ratatui`.

### Scoop (Windows)

```powershell
scoop bucket add nikitao13 https://github.com/nikitao13/scoop-bucket
scoop install nikitao13/dog
```

*(Include the `nikitao13/` prefix — Scoop's default `main` bucket already contains a different `dog` DNS client.)*

Prebuilt archives (with `SHA256SUMS.txt` and build attestations) are also available on the [Releases](https://github.com/nikitao13/dog/releases) page.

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
