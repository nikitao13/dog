# Record a preview GIF for README.md with VHS (https://github.com/charmbracelet/vhs):
#   vhs demo.tape
#
# Make sure `dog` is installed on your PATH first:
#   cargo install --path .

Output assets/demo.gif

Set FontSize 14
Set Width 900
Set Height 560
Set Padding 16
Set Framerate 24
Set Theme "Catppuccin Mocha"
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
