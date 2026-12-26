# Image

![Image](images/image.png)

A PNG picture from the theme's folder. Use it for icons and logos. Transparent parts stay transparent. A picture behind
everything is better as the theme's [background](common.md#a-theme).

## Example

```toml
[[element]]
type = "image"
path = "chip.png"
at = [20, 20]
```

## Parameters

| Parameter | Values | Default | Meaning |
|---|---|---|---|
| `path` | PNG file | required | File in the theme's folder, also in a folder inside it: `icons/chip.png` |
| `at` | `[x, y]` | required | Top left corner, in pixels from the top left of the display |
| `size` | `"auto"` or `[width, height]` | `"auto"` | `"auto"` is the picture's own size. Other sizes stretch it |
| `rotation` | number from -360 to 360 | `0` | Degrees clockwise around the center, see [rotation](common.md#rotation) |

## Looks

![Sizes](images/image-sizes.png)

[Source](examples/image-sizes/theme.toml)

## Common mistakes

- **The picture is distorted.** `size` does not keep the proportions. Give both sides in the proportion of the picture.
- **JPEG, SVG or WebP.** Only PNG works, up to 4096 pixels on a side. Another format needs converting, not renaming.
- **The file is not in the theme's folder:**

```toml
# Error: file "missing.png" not found
[[element]]
type = "image"
path = "missing.png"
at = [20, 20]
```

- **The path leaves the theme's folder.** A theme has to work after it is copied, so its files are inside it:

```toml
# Error: "../chip.png" is outside the theme folder
[[element]]
type = "image"
path = "../chip.png"
at = [20, 20]
```
