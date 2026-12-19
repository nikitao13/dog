# Record a preview GIF for README.md with VHS (https://github.com/charmbracelet/vhs):
#   vhs demo.tape
#
# Make sure `dog` is installed on your PATH first:
#   cargo install --path .

Output assets/preview.gif

Set FontSize 14
Set Width 900
Set Height 560
Set Padding 16
Set Framerate 24
Set Theme { "name": "Black", "black": "#000000", "red": "#ff5555", "green": "#50fa7b", "yellow": "#f1fa8c", "blue": "#8be9fd", "magenta": "#ff79c6", "cyan": "#8be9fd", "white": "#f8f8f2", "brightBlack": "#6272a4", "brightRed": "#ff6e6e", "brightGreen": "#69ff94", "brightYellow": "#ffffa5", "brightBlue": "#d6acff", "brightMagenta": "#ff92df", "brightCyan": "#a4ffff", "brightWhite": "#ffffff", "background": "#000000", "foreground": "#f8f8f2", "selection": "#44475a", "cursor": "#f8f8f2" }
Set WindowBar Colorful

Hide
Type "dog"
Enter
Sleep 500ms
Show

# dots mode (red) — long enough to catch a spin + double-woof (~2.6s)
Sleep 3.5s

# dots mode (cyan)
Up
Sleep 2s

# signal mode (green)
Up
Type "d"
Sleep 2.5s

# blocks mode (amber)
Up
Type "d"
Sleep 2.5s

# ascii mode (pink)
Up
Type "d"
Sleep 2.5s

# quit cleanly
Type "q"
