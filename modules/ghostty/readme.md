# [ghostty](https://github.com/ghostty-org/ghostty)

## NVIDIA Application Profile

`50-ghostty-no-vidmem-reuse.json` in `~/.nv/nvidia-application-profiles-rc.d`
sets `GLVidHeapReuseRatio` to 0 for the `ghostty` process. The OpenGL part of
the NVIDIA driver then keeps no freed video memory in the pool of the process
for later reuse. The profile file of the driver sets the same value for
plasmashell, kwin and Xwayland.

With driver 620.85.02 on Wayland, NVIDIA did not move a buffer to system memory
when the video memory was full
([NVIDIA/egl-wayland#185](https://github.com/NVIDIA/egl-wayland/issues/185)). A
window that needed a new buffer then, such as for a resize, stopped drawing.

`i.user.sh` creates the folder, so that stow links only the file and other
profiles can go next to it.
