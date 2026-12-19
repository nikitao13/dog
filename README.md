# dog

A tiny 3D spinning, barking, chonky mini dachshund that lives in your terminal.
Built in Rust with [ratatui](https://ratatui.rs) and SDF raymarching.

<img src="assets/demo.gif" alt="dog spinning and barking in the terminal" width="450">

- **4 render modes:** Braille dot-field (`dots`), animated wave `signal` field, `blocks` (half-blocks), and classic `ascii`
- **7 color palettes:** `red`, `cyan`, `green`, `amber`, `pink`, `violet`, `white`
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

### Prebuilt binaries

Download the archive for your OS from the [Releases](https://github.com/nikitao13/dog/releases) page and extract it.

- **macOS / Linux:** move `dog` somewhere on your `PATH` (e.g. `~/.local/bin` or `/usr/local/bin`).
- **Windows:** move `dog.exe` into a folder on your `PATH` (e.g. `%USERPROFILE%\.local\bin`), then run `dog` in a new terminal. To add that folder to your user `PATH` in PowerShell:

  ```powershell
  $bin = "$HOME\.local\bin"
  New-Item -ItemType Directory -Force -Path $bin | Out-Null
  Move-Item .\dog.exe $bin -Force
  $path = [Environment]::GetEnvironmentVariable("Path", "User")
  if ($path -notlike "*$bin*") {
    [Environment]::SetEnvironmentVariable("Path", "$path;$bin", "User")
  }
  ```

> **Note:** Prebuilt Windows binaries are currently unsigned, so Windows SmartScreen may show a warning on first run. If you prefer not to run an unsigned executable, install from source with `cargo install` above.

#### Verifying downloads

Starting with the next release after `v0.1.0`, every release includes `SHA256SUMS.txt` and GitHub build provenance attestations built in [`.github/workflows/release.yml`](.github/workflows/release.yml).

```sh
# macOS / Linux
sha256sum -c SHA256SUMS.txt --ignore-missing
```

```powershell
# Windows (PowerShell)
Get-FileHash .\dog-*.zip -Algorithm SHA256
# Compare the hash against the matching line in SHA256SUMS.txt
```

If you have the [GitHub CLI](https://cli.github.com/), you can also verify that the archive was built by this repository's GitHub Actions workflow:

```sh
gh attestation verify <downloaded-archive> --repo nikitao13/dog
```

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
