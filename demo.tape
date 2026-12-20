# Record a vivid, seamless single-mode preview for README.md with VHS (https://github.com/charmbracelet/vhs):
#   vhs demo.tape
#
# Records as full-RGB .gif (avoiding yuv420p chroma subsampling that washes out red dots on black),
# then wraps the tail into the head with a 0.16s crossfade and optimizes to 64 colors:
#   ffmpeg -y -i assets/raw_dots.gif \
#     -filter_complex "[0:v]trim=start=0.16:end=6.28,setpts=PTS-STARTPTS,setsar=1[main];[0:v]trim=start=6.28:end=6.44,setpts=PTS-STARTPTS,setsar=1[tail];[0:v]trim=start=0:end=0.16,setpts=PTS-STARTPTS,setsar=1[head];[tail][head]xfade=transition=fade:duration=0.16:offset=0,setsar=1[blend];[main][blend]concat=n=2:v=1:a=0,fps=18[out];[out]split[s0][s1];[s0]palettegen=max_colors=64:stats_mode=diff[p];[s1][p]paletteuse=dither=none:diff_mode=rectangle" \
#     assets/dog.gif
#
# Make sure `dog` (v0.2.2+) is installed on your PATH or built at .\target\release\dog.exe.

Output assets/raw_dots.gif

Set FontSize 14
Set Width 900
Set Height 560
Set Padding 16
Set Framerate 30
Set Theme { "name": "Black", "black": "#000000", "red": "#ff5555", "green": "#50fa7b", "yellow": "#f1fa8c", "blue": "#8be9fd", "magenta": "#ff79c6", "cyan": "#8be9fd", "white": "#f8f8f2", "brightBlack": "#6272a4", "brightRed": "#ff6e6e", "brightGreen": "#69ff94", "brightYellow": "#ffffa5", "brightBlue": "#d6acff", "brightMagenta": "#ff92df", "brightCyan": "#a4ffff", "brightWhite": "#ffffff", "background": "#000000", "foreground": "#f8f8f2", "selection": "#44475a", "cursor": "#f8f8f2" }
Set WindowBar Colorful

Hide
Type ".\target\release\dog.exe"
Enter
Sleep 200ms
Up 6
Sleep 1.2s
Show

# One full 360° spin (~6.28s) + buffer for the 0.16s seam crossfade
Sleep 6.8s

Type "q"
