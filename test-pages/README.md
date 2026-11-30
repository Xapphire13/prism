# Test pages

Reference content for the first rendering milestone: local HTML with a small CSS subset.
Every page is self-contained (inline `<style>` only) and says in its own text what correct
rendering looks like, so it can be judged by eye.

```sh
cargo run -p prism -- test-pages/kitchen-sink.html
```

| Page | Exercises |
| --- | --- |
| `selectors.html` | Selector kinds, combinators, specificity, source order, `!important`, inline style. Every bar should be green. |
| `inheritance.html` | Inherited vs non-inherited properties, `inherit`, `initial`. |
| `box-model.html` | Margins, padding, per-side borders and shorthands, px/% sizes, nesting. |
| `typography.html` | Font-size units and keywords, em compounding, weight, style, families, line-height, alignment, white-space. |
| `colors.html` | Named, hex (3/4/6/8), `rgb()`/`rgba()`, `transparent`, `currentcolor`. |
| `ua-defaults.html` | The built-in stylesheet: headings, paragraphs, lists, inline formatting, `pre`, hidden elements. |
| `robustness.html` | Malformed CSS that must not break neighbouring rules. Every bar should be green. |
| `custom-properties.html` | Custom properties and `var()`: fallbacks, inheritance, `!important`, cycles, shorthands, invalid substitutions. Every bar should be green. |
| `media-queries.html` | `@media` types, widths, ranges, `and`/`or`/`not`, malformed queries, `@supports`, and `prefers-color-scheme`. At 800px wide every bar should be green; resize and switch appearance to see the last two boxes change. |
| `positioning.html` | `position` relative/absolute/fixed, offsets and percentages, static positions, shrink-to-fit, `z-index` and stacking contexts, `overflow: hidden`, `visibility`, `opacity`, relative inline spans. Every bar should be green. |
| `inline-block.html` | `display: inline-block` in lines of text, shrink-to-fit, baselines, `vertical-align`, `text-indent` and `word-spacing`. Compare with another browser. |
| `sizing.html` | `box-sizing`, `min-`/`max-width` and `-height`, `calc()` and `clamp()`. Green boxes fill red slots exactly. |
| `images.html` | `<img>` with PNG, ICO and SVG: natural sizes, `width`/`height` attributes, aspect ratio, CSS sizes, block and positioned images, missing images. Images are in `images/`, drawn for these tests. |
| `backgrounds.html` | `background-image` sprites, tiling, `background-size` (`cover`, `contain`, lengths), `background-position` keywords and edge offsets, the `background` shorthand, and `linear-gradient()`. Compare with another browser. |
| `form-controls.html` | Text fields (values, placeholders, `size`), text areas, buttons, selects (the `selected` option), checkboxes and radio buttons, tall fields centring their text, and `appearance: none`. Compare with another browser. |
| `floats.html` | Text flowing around left and right floats, `clear`, a grid of floats snagging, boxes that start a formatting context sitting beside floats, a float within a line, and an inline-block beside a floated sidebar. Compare with another browser. |
| `generated-content.html` | `::before` and `::after`: text, quotes, separators, inline-block badges, and a clearfix holding floats. Compare with another browser. |
| `columns.html` | Multi-column layout: `column-count`, `column-width`, `columns` and `column-gap`, balancing text lines, inline-block list items and boxes. Compare with another browser. |
| `border-radius.html` | Rounded corners: radii in px and %, elliptical and per-corner radii, rings, mixed border widths and colors, gradients, clipped overflow, and images. Compare with another browser. |
| `box-shadow.html` | `box-shadow`: offsets, blur, spread, `currentcolor`, rounded shadows, inset shadows, lists of shadows, and shadows not drawn under a transparent box. Compare with another browser. |
| `filters.html` | `filter`: `invert()`, `grayscale()`, `brightness()`, `saturate()` and `opacity()` on images and boxes with text, lists of filters, and a `url()` filter overridden by `invert()`. Compare with another browser. |
| `flexbox.html` | `display: flex`: `justify-content`, `gap`, `flex` grow, shrink and basis, `max-width` and automatic minimum sizes, `align-items` (including baseline), wrapping, `row-reverse`, `order`, auto margins, columns (wrapping and growing), `inline-flex`, and text and images as items. Compare with another browser. |
| `text-overflow.html` | `text-overflow: ellipsis` and `clip` on lines that overflow boxes that clip them: plain text, underlined links, two values, a flex item, and a wrapping box with one overlong word. Compare with another browser. |
| `stylesheets.html` | `<link rel=stylesheet>` with `@import` (nested, with media and `supports()`), `media` attributes, alternate and print sheets, a Latin-1 sheet with `@charset`, and `url()` relative to its sheet. Sheets are in `stylesheets/`. Every bar should be green. |
| `refresh.html` | `<noscript>` content shown and its styles applied (Prism runs no scripts), and a `<meta http-equiv=refresh>` that goes to the kitchen sink after three seconds, replacing this page in the history. |
| `links.html` | Pointer interaction: `:hover`/`:active` on elements and ancestors, relative, absolute, fragment, nested and script links, and text decorations. Judge by hovering and clicking. |
| `kitchen-sink.html` | A realistic article combining all of the above. |

Tests in `crates/prism-css/tests` load these files and assert computed styles on elements by id,
so keep those ids stable when editing.
