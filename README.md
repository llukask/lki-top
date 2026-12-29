# lki-top

A graphical system monitor inspired by
[btop](https://github.com/aristocratos/btop), built on
[gpui](https://github.com/zed-industries/zed/tree/main/crates/gpui).
Linux only. It lays its readings out as tiles and colors them with btop
themes.

It shows:

- CPU usage over time, with temperature and clock, and a small graph
  for each core. Also AMD and NVIDIA GPU usage over time, VRAM,
  temperature and power.
- Memory as one bar of used, cached and free, with swap when there is
  some, over a graph of used memory, and each disk's space and read and
  write rates.
- The output of a Corsair HX…i or RM…i power supply over time, split
  into what the GPUs draw and the rest, with its rails, temperatures
  and fan.
- Network traffic for the physical interfaces together, or for one
  interface.
- Processes beside the other tiles, or the full table across the window
  (`a`). As a list or a tree, sorted by btop's "cpu lazy" order by
  default, with a filter, signals and a detail panel.

## Running

With Nix:

    nix run github:llukask/lki-top

Without Nix, install a Rust toolchain and the libraries gpui needs
(xkbcommon, xcb, wayland, vulkan-loader, fontconfig, freetype), then:

    cargo run --release

## Using it

Press `?` to list every key. Each key hint on screen also works as a
button, and right-clicking a process opens a menu.

lki-top saves the theme, refresh rates, sort, tree view and network
interface to `$XDG_CONFIG_HOME/lki-top/settings`. It always starts with
the compact process list.

## Themes

`c` and `C` step through the themes. lki-top ships btop's default theme
and the four Catppuccin flavors. It also reads btop `.theme` files from
btop's theme directories and from `~/.config/lki-top/themes`.

## License

MIT. The bundled themes keep their own licenses: btop's default theme
is Apache-2.0 (`themes/btop.LICENSE`), the Catppuccin themes are MIT
(`themes/catppuccin.LICENSE`).
