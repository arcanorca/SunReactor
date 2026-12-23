# Status bar and keyboard shortcuts without Plasma

`sunreactor.sh` needs `jq` and `sunreactorctl`.

## Waybar

```sh
cp contrib/waybar/sunreactor.sh ~/.config/waybar/
```

Merge the block in `config.jsonc` into your Waybar config. Scroll changes the
brightness, click pauses or resumes, right click returns to the sun. Style the
states with `#custom-sunreactor.auto`, `.held`, `.paused`, `.problem` and
`.offline`.

## Keyboard shortcuts

Bind the same script. Sway (`~/.config/sway/config`):

```
bindsym $mod+F6 exec ~/.config/waybar/sunreactor.sh down
bindsym $mod+F7 exec ~/.config/waybar/sunreactor.sh up
bindsym $mod+F8 exec ~/.config/waybar/sunreactor.sh toggle
```

Hyprland (`hyprland.conf`):

```
bind = SUPER, F6, exec, ~/.config/waybar/sunreactor.sh down
bind = SUPER, F7, exec, ~/.config/waybar/sunreactor.sh up
bind = SUPER, F8, exec, ~/.config/waybar/sunreactor.sh toggle
```

## Any other bar

`sunreactorctl status --json` prints the daemon's status as one JSON object, or
`{"daemon_alive":false}` when it is not running.
