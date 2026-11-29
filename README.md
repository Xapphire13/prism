# Prism

An experimental web browser written in Rust, built from the ground up — including the renderer.

JavaScript support is deferred for now; the initial focus is parsing, layout, and rendering.

## Building

```bash
cargo run -p prism -- [page.html]
```

Prism's UI is built with [FernUI](https://gitlab.com/Xapphire13/fernui), which is expected in a sibling checkout at `../fernui`.

## Crates

| Crate | Purpose |
|---|---|
| `prism-dom` | The document tree, and HTML parsing into it (html5ever) |
| `prism-css` | CSS parsing, selector matching and the cascade |
| `prism-layout` | The box tree and layout |
| `prism-paint` | Display lists, and painting them into a Vello scene |
| `prism` | The browser app |

## License

MIT — see [LICENSE](LICENSE).
