# Components

What a theme can show. Click a name for its parameters, looks and common mistakes. Colors, sensors, fonts and the rest that
components share are in [What all components share](common.md).

| Component | | Use it for |
|---|---|---|
| [Text](text.md) | ![Text](images/text.png) | Names, numbers and units |
| [Digit board](digit_board.md) | ![Digit board](images/digit_board.png) | Large numbers, clocks |

## Meters

| Component | | Use it for |
|---|---|---|
| [Bar](bar.md) | ![Bar](images/bar.png) | A value along a plain bar |
| [Ring](ring.md) | ![Ring](images/ring.png) | A value along a circle or an arc, with ticks |
| [Segments](segments.md) | ![Segments](images/segments.png) | A bar of cells, or a rounded bar |
| [Two-way bar](two_way_bar.md) | ![Two-way bar](images/two_way_bar.png) | Two values that belong together |
| [Stacked bar](stacked_bar.md) | ![Stacked bar](images/stacked_bar.png) | Parts of a whole, such as memory |

## Pictures and shapes

| Component | | Use it for |
|---|---|---|
| [Image](image.md) | ![Image](images/image.png) | Icons and logos |
| [Rectangle](rectangle.md) | ![Rectangle](images/rectangle.png) | Cards and frames |
| [Ellipse](ellipse.md) | ![Ellipse](images/ellipse.png) | Dots and circles |
| [Line](line.md) | ![Line](images/line.png) | Separators |
| [Triangle](triangle.md) | ![Triangle](images/triangle.png) | Arrows and marks |

## Pages

| Component | | Use it for |
|---|---|---|
| [Carousel](carousel.md) | ![Carousel](images/carousel.png) | Several pages of components in one place |

## Try an example

Every screenshot is a theme in [examples](examples). This draws one into a file, without a display:

```powershell
cargo run -- --theme docs/components/examples/ring-looks --preview target/preview.png
```

## Keep these pages up to date

`just docs` takes the parameters, their values and defaults from the code, copies the examples into the pages and takes all
screenshots. Only the explanations are written by hand. `just check` fails when a page is out of date.

For a new component add `examples/<type>/theme.toml` and a row above, and run `just docs`: it starts the page. Then fill
the last column of its table. A further folder in `examples` gives a further screenshot in `images`.
