# eagle

report on your data

eagle serves reports, each a Lua file that [hawk](https://github.com/muhmud/hawk) runs,
so a report can read anything hawk reads: CSV, JSON, Parquet and other files,
PostgreSQL, MySQL, HTTP APIs and other hawks.

```sh
cargo run -- examples/reports
# eagle: serving http://127.0.0.1:8080
```

## A report

```lua
local orders = source "orders.csv"

return report {
  title = "Revenue by country",
  params = {
    param.date { "since", label = "Since", default = "2026-11-01" },
    param.choice { "product", options = { "widget", "gadget", "gizmo" } },
  },
  data = function(p)
    local since, chosen = p.since, p.product
    return orders
      :where |date(day) >= since and (chosen == nil or product == chosen)|
      :select { "country", revenue = sum |qty * price|, orders = count() }
      :sort { desc "revenue" }
  end,
  view = {
    chart.bar { x = "country", y = "revenue", title = "Revenue" },
    grid { title = "By country" },
  },
}
```

- A file `NAME.lua` in the directory is served at `/r/NAME`. eagle runs in the
  directory, so paths are relative to it. A file is read again for each request.
- `params` are a form above the report. `param.text`, `param.number`, `param.date` and
  `param.choice` each take the param's name first, and `label`, `default`, and for a
  choice, `options`. `data` is given their values by name, where an empty one is nil.
- `data` returns a hawk stream. A page shows its first 1,000 rows, and links download
  all of them as CSV, JSON or Parquet.
- `view` lists what the page shows: `chart.bar`, `chart.line`, `chart.area` and
  `chart.point`, with `x`, `y` and an optional `color` column, drawn with
  [Vega-Lite](https://vega.github.io/vega-lite/), and `grid`, a table of the rows.
- Copy a param to a local before a lambda uses it, as above. A column of the same
  name hides a local in a lambda. A stream of another hawk, from
  `connect("hawk://...")`, runs its steps there, and they cannot read a global or a
  table such as `p`.

## Building

With nix:

```sh
nix build                                          # hawk from github:muhmud/hawk
nix build --override-input hawk path:../hawk       # hawk from a local checkout
nix develop                                        # a shell with cargo and the libraries
```

With cargo, eagle builds against hawk in `../hawk`, whose Lua it patches in the same
way; see `[patch.crates-io]` in `Cargo.toml`.
