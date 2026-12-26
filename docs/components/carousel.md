# Carousel

![Carousel](images/carousel.png)

A frame with pages of other elements that take turns. Use it when there is more to show than room on the display.

Each `[[element.page]]` starts a page, and each `[[element.page.element]]` below it is an element of that page. Positions
on a page count **from the corner of the carousel**, and what reaches out of its frame is cut off. The carousel has no
background of its own, so the example has a rectangle behind it.

## Example

```toml
[[element]]
type = "rectangle"
at = [20, 20]
size = [240, 84]
color = "#222734"
radius = 12

[[element]]
type = "carousel"
at = [20, 20]
size = [240, 84]
seconds = 5
dot_track = "#46506a"

[[element.page]]

[[element.page.element]]
type = "text"
text = "CPU"
at = [12, 34]
font = "segoeuib.ttf"
font_size = 22
color = "#828ca0"

[[element.page.element]]
type = "text"
text = "{cpu/load/total|0}%"
at = [228, 34]
align = "right"
font = "segoeuib.ttf"
font_size = 26
color = "#ebeef5"

[[element.page.element]]
type = "bar"
sensor = "cpu/load/total"
at = [12, 48]
size = [216, 14]
color = "#46a0ff"
track = "#0c0e14"

[[element.page]]

[[element.page.element]]
type = "text"
text = "GPU"
at = [12, 34]
font = "segoeuib.ttf"
font_size = 22
color = "#828ca0"

[[element.page.element]]
type = "text"
text = "{gpu0/load/total|0}%"
at = [228, 34]
align = "right"
font = "segoeuib.ttf"
font_size = 26
color = "#ebeef5"

[[element.page.element]]
type = "bar"
sensor = "gpu0/load/total"
at = [12, 48]
size = [216, 14]
color = "#3ecf8e"
track = "#0c0e14"
```

## Parameters

| Parameter | Values | Default | Meaning |
|---|---|---|---|
| `at` | `[x, y]` | required | Top left corner, in pixels from the top left of the display |
| `size` | `[width, height]` | required | Size of the frame in pixels |
| `seconds` | number from 1 to 3600 | `5` | How long a page stays |
| `transition` | `"wipe"`, `"cut"` | `"wipe"` | `wipe` uncovers the next page from left to right, `cut` changes at once |
| `dots` | `"show"`, `"hide"` | `"show"` | Whether dots at the bottom show which page is on. A single page has none |
| `dot_color` | color | `"#ebeef5"` | Color of the dot of the current page |
| `dot_track` | color | `"#222734"` | Color of the other dots |
| `page` | 1 to 12 pages | required | The pages, each written as `[[element.page]]` |

## Looks

During a wipe:

![During a wipe](images/carousel-wipe.png)

After it:

![The second page](images/carousel-second.png)

## Common mistakes

- **A page is empty.** Its elements have positions of the display. In a carousel at `[20, 300]` an element at `[32, 334]`
  must be written as `[12, 34]`.
- **An element is on the display, not on the page.** It was written as `[[element]]`. On a page it is
  `[[element.page.element]]`.
- **The dots cover something.** They take the lowest 10 pixels of the frame. Leave them free or write `dots = "hide"`.
- **A carousel on a page:**

```toml
# Error: a carousel cannot be on a page of another element
[[element]]
type = "carousel"
at = [20, 20]
size = [240, 84]

[[element.page]]

[[element.page.element]]
type = "carousel"
at = [0, 0]
size = [240, 84]
page = [{}, {}]
```
