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
- `view` lists what the page shows, one under another:
  - `chart.bar`, `chart.line`, `chart.area` and `chart.point`, with `x`, `y` and an
    optional `color` column of series, and `chart.heatmap`, whose cells of `x` by `y`
    are shaded by the number in `color`. They are drawn with
    [Vega-Lite](https://vega.github.io/vega-lite/). A bar whose `x` is the number
    lies on its side.
  - `grid`, a table of the rows whose columns sort when their heading is clicked.
    `columns` chooses which it shows, and `bars` which have a bar beside the number.
  - `stat`, one number from the first row: `value`, with an optional `change`
    column holding a fraction, what it is `against`, and a `trend` line of
    `{ from = ..., x = ..., y = ... }`.
  - `row { ... }`, views side by side, each taking a share of the row by its `span`.

  Each takes a `title`.
- Copy a param to a local before a lambda uses it, as above. A column of the same
  name hides a local in a lambda. A stream of another hawk, from
  `connect("hawk://...")`, runs its steps there, and they cannot read a global or a
  table such as `p`.

## A dashboard

`examples/reports/sales.lua` is a dashboard of a year of sales. It shows:

- headline numbers, each against the period before;
- revenue over time;
- where the revenue came from;
- the top customers and products.

A report like it can use these:

- `data` may be a table of datasets by name, each a function of the params, and a
  view names the one it shows with `from = "by_region"`. Each has its own download.
- `pick = "region"` on a chart makes a click on a mark set the param `region` to the
  mark's value of the column of the same name, and a second click clears it. While the
  param is set, the other marks are faint. A dataset can leave out its own pick, so
  that its chart still shows every region.
- `brush = { "from", "to" }` on a chart over time makes dragging across it set those
  two date params to the days dragged over, which zooms in. A double-click sets them
  back to their defaults.
- `format = { revenue = "$,.0f" }` writes a column's numbers in a
  [d3-format](https://d3js.org/d3-format) pattern, the same one on axes, in tooltips,
  in grids and in stats. eagle reads `[+][$][,][.precision][~]` then `f`, `d`, `%` or `s`.
- `labels = { avg_order = "Average order" }` names a column on the page. By default it
  is named for itself, with spaces for `_` and a capital first letter.
- A series column named for a `param.choice` keeps the colours of the param's options,
  so filtering doesn't repaint it.

## Building

With nix:

```sh
nix build                                          # hawk from github:muhmud/hawk
nix build --override-input hawk path:../hawk       # hawk from a local checkout
nix develop                                        # a shell with cargo and the libraries
```

With cargo, eagle builds against hawk in `../hawk`, whose Lua it patches in the same
way; see `[patch.crates-io]` in `Cargo.toml`.
