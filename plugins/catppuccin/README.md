# Catppuccin

The three dark flavors of [Catppuccin](https://catppuccin.com), Mocha, Macchiato and Frappé, as Rokan themes: the
interface and the terminal. A local plugin: it is data only and runs no code.

Every color is one of the flavor's own, taken from version 1.8.0 of the official
[palette](https://github.com/catppuccin/palette) and used as the
[style guide](https://github.com/catppuccin/catppuccin/blob/main/docs/style-guide.md) says where it covers the case.
The three files differ only in the flavor:

| Rokan | Catppuccin |
|---|---|
| window and terminal background | Base |
| side panels, menus and dialogs; toolbar and input fields | Mantle; Crust |
| buttons, hovered rows; selected rows and tabs, hovered buttons | Surface 0; Surface 1 |
| hairlines; separators; empty part of a meter; borders | Surface 0; Surface 1; Surface 2; Overlay 0 |
| text; secondary; tertiary and icons; disabled | Text; Subtext 1; Subtext 0; Overlay 1 |
| main button, switches | Lavender |
| ok, warning, alert, information | Green, Yellow, Red, Blue |
| cursor; the 16 terminal colors | Rosewater; the palette's `ansiColors` |

The contrast was calculated, not judged in the app: text reaches at least 4.7 on every background including a selected
row, disabled text 3.6 on the window, the lowest values being Frappé's.

`LICENSE` is Catppuccin's own (MIT) and is part of the package.
