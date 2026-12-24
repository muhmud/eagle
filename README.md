# eagle

report on your data

eagle serves reports, each a Lua file that [hawk](https://github.com/muhmud/hawk) runs,
so a report can read anything hawk reads: CSV, JSON, Parquet and other files,
PostgreSQL, MySQL, HTTP APIs and other hawks.

```sh
cargo run -- serve examples/reports
# eagle: serving http://127.0.0.1:8080
```

`examples/reports` has a sales dashboard, a gallery of each kind of chart, and a page of
each kind of control.

## A report

```lua
local orders = source "orders.csv"

return report {
  title = "Revenue by country",
  params = {
    param.date { "since", label = "Since", default = "2026-11-01" },
    param.multi { "product", options = { "widget", "gadget", "gizmo" } },
  },
  data = function(p)
    local since, chosen = p.since, p.product
    return orders
      :where |date(day) >= since and among(product, chosen)|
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
- `data` returns a hawk stream, or is a table of datasets by name, each a function of
  the params; a view names the one it shows with `from = "by_region"`.
- `view` lists what the page shows, one under another.
- Copy a param to a local before a lambda uses it, as above. A local hides a column
  of the same name in a lambda, so name them apart. A stream of another hawk, from
  `connect("hawk://...")`, runs its steps there, and they cannot read a global or a
  table such as `p`.
- `among(value, list)` is whether a list has a value, where a nil list, as of a param
  left empty, has every value.

## Data

```lua
data = {
  by_region = function(p) ... end,
  slow = dataset { function(p) ... end, cache = "10m", timeout = "2m", rows = 5000 },
  orders_of = dataset { function(p, row) ... end, cache = false },
},
```

- A dataset runs only if a view shown needs it, and at most once a request.
- Its rows are cached for `cache`, a minute by default, or not at all with
  `cache = false`. A run is reused while the params it read are the same, so a
  dataset that does not read `p.region` does not run again when the region changes.
  `eagle serve --dev` forgets the cache when a file changes.
- `timeout`, 30 seconds by default, stops a dataset that runs longer. A dataset's Lua
  may use 512 MB of memory more than it did before it ran.
- A page is given the first `rows` rows, 1,000 by default, and says so when there are
  more. Each view's menu downloads every row as CSV, JSON or Parquet, or shows the rows
  in a drawer.
- A report sets the defaults of all of its datasets with `cache`, `timeout` and `rows`.
- A length of time is a number of seconds or text such as `"30s"`, `"5m"`, `"1h"`.

## Controls

Each param is a control, named first: `param.multi { "region", label = "Region", ... }`.
A param's state is in the page's URL, so a page can be bookmarked and shared, and Back
goes to the params before. Params are read in the order written, so a param's options
and `when` can depend on those before it.

| Control | Gives the data | Options |
|---|---|---|
| `text`, `search` | text | `placeholder`; `search` runs as it is typed |
| `number` | a number | `min`, `max`, `step` |
| `date` | a date | `min`, `max` |
| `choice` | one value | `options`, `style` = `"select"`, `"buttons"` or `"radios"`, `all` (the text of no choice) |
| `multi` | a list, or nil for none | `options`, `source`, which searches them as they are typed |
| `buttons`, `radios` | one value | `options` |
| `checks` | a list, or nil | `options` |
| `top` | a number, or nil for all | `options`, by default 5, 10, 25 and 50 |
| `toggle` | true or false | `text` |
| `slider` | a number | `min`, `max`, `step` |
| `range` | `{ from, to }`, or nil | `min`, `max`, `step`; a chart can `brush` it |
| `tags` | a list, or nil | `options`, `source` |
| `list` | a list of what was pasted, split at commas, spaces and lines | `rows` |
| `tree` | a list, or nil | `nodes`, each `{ value, label, children = { ... } }`, or a function of the params giving them |
| `daterange` | `{ from, to, preset }`, or nil for all time | `presets`, `today`; a chart can `brush` it |
| `grain` | `"day"`, `"week"`, `"month"`, `"quarter"` or `"year"` | `options` |
| `compare` | `"period"` or `"year"`, or nil | |

- `options` is a list of values, of `{ value, label }` pairs, or a function of the text
  typed and the params, giving such a list or a stream whose first two columns are the
  value and the label.
- `default` is the state at first: a value, a list, or for a `daterange` a preset such
  as `"last_30d"` or `{ "custom", from = "2026-01-01", to = "2026-03-31" }`.
- `required = true` holds back the views until it has a value. `strict = true` drops a
  value that is not among the options, as when an earlier param narrows them.
- `when = function(p) ... end` shows the control only while it gives true.
- A value that cannot be read, such as a number of `"abc"`, is shown beside its
  control, and the data is given nil.
- `apply = "button"` on the report waits for its Apply button, and not each change.
- `trunc(day, grain)`, `months_after(day, n)` and `shift(range, how)` help with dates,
  the last giving the days that a `compare` param compares a `daterange` with.

### A control of your own

A control is a table of Lua functions, so a report, or an agent writing one, can make
its own; `controls.lua` defines one that drills down a hierarchy.

```lua
control "rating" {
  read = function(s, c, p) return tonumber(s[1]) end,       -- the state to a value
  render = function(ui, s, c, p)                            -- the value to ui blocks
    return ui.buttons { values = s, options = { 1, 2, 3, 4, 5 } }
  end,
  pick = function(s, value, add, c) return { value } end,   -- a click on a chart
  brush = function(s, first, last, c) return { first } end, -- a drag across a chart
}
```

`s` is the state, a list of values with parts by name, e.g.
`{ "custom", from = "2026-01-01" }`. `c` is the param, and `p` the params before it.
`extends = "choice"` takes the functions it leaves out from another control.

`render` gives blocks of `ui`, which eagle draws and escapes: `input`, `select`, `multi`,
`buttons`, `radios`, `checks`, `toggle`, `slider`, `range`, `tags`, `textarea`, `tree`,
`group` of blocks, `note`, and `button { "text", state = { ... } }`, which sets the
state when clicked. A block with `part = "from"` sets that part of the state.

A report cannot run JavaScript. `ui.widget { name = "stars", props = { ... } }` draws
`<eagle-stars>`, a custom element of the operator's own, from the directory that
`eagle serve --widgets DIR` names; see `examples/widgets/stars.js`.

## Views

Every option of a view may be a function of the params, so that, for one, a button
param switches the measure a chart shows: `y = function(p) return p.measure end`.
`when = function(p) ... end` shows a view only while it gives true. Each takes a
`title`, a `note` under it, and a `span`, its share of a row.

- `chart.bar`, `chart.line`, `chart.area` and `chart.point`, with `x`, `y`, an
  optional `color` column of series and a `size` column for bubbles. A bar whose `x` is
  the number lies on its side. `stack = "normalize"` stacks to 100%, and `"none"`
  overlaps.
- `chart.heatmap`, whose cells of `x` by `y` are shaded by the number in `color`.
- `chart.pie`, of `y` by `x`, a ring with `donut = true`.
- `chart.histogram` of the numbers in `x`, in `bins` ranges.
- `chart.box`, the spread of `y` by `x`.
- `chart.funnel`, a narrowing bar of `y` for each stage `x`.
- `chart.waterfall`, the changes `y` of each step `x`, with a last bar named `total`.
- `chart.combo`, bars of `y` and a line of `line` on the same axis.
- `chart.map`, countries shaded by `color` where `key` is a country's English name or
  ISO code, or points at `lat` and `lon` sized by `size`.
- Any chart takes `rules = { { y = 1000, label = "Target" } }`, lines across it,
  `trend = true`, a line of the linear regression of each series, and `facet`, a
  column whose values each get a small chart.
- `grid`, a table whose columns sort when their heading is clicked. `columns` chooses
  which it shows, `bars` which have a bar beside the number, `heat` which are shaded,
  `totals = true` adds them up, `page = 25` pages them, `freeze = true` keeps the first
  column in view, and `links = { customer = "/r/customer?id={id}" }` links cells.
- `stat`, one number from the first row: `value`, with an optional `change` column
  holding a fraction, what it is `against`, a `target`, and a `trend` line of
  `{ from = ..., x = ..., y = ... }`.
- `crosstab`, a pivot: `rows` and `columns` of columns, and `values` of how to add up
  each, `{ revenue = "sum", orders = "count" }`, with `"avg"`, `"min"` and `"max"`. hawk
  groups the data by every row and column, and eagle adds up the subtotals of each
  level, which open and close, and the totals. `open` is how many levels are open at
  first, and `heat = true` shades the cells.
- `text "**markdown**"`, whose HTML is escaped.
- `row { ... }` side by side, `column { ... }` one under another,
  `section { "Title", ..., closed = true }`, and `tabs { tab { "Title", ... }, ... }`,
  whose hidden tabs do not run.

Clicking:

- `pick = "region"` on a chart has a click on a mark pick its value of the column of
  the same name for the param `region`, with the control's `pick`. For a choice, a
  second click clears it, and shift-click adds to those picked. While a param has
  values, the chart shows them bright and the rest faint. A dataset can leave out its
  own pick, so that its chart still shows every region.
- `brush = "when"` on a chart has dragging across its `x` set a `daterange` or `range`
  param to the values dragged over. A double-click sets it back.
- `link = "/r/customer?id={id}"` on a chart or grid goes to a URL filled from the row
  clicked.
- `detail = "orders_of"` on a chart or grid shows, in a drawer, a dataset given the
  params and the row clicked.

Report options:

- `format = { revenue = "$,.0f" }` writes a column's numbers in a
  [d3-format](https://d3js.org/d3-format) pattern, the same one on axes, in tooltips,
  in grids and in stats. eagle reads `[+][$][,][.precision][~]` then `f`, `d`, `%` or `s`.
- `labels = { avg_order = "Average order" }` names a column on the page. By default it
  is named for itself, with spaces for `_` and a capital first letter.
- A series column named for a param keeps the colours of the param's options, so
  filtering doesn't repaint it.
- `refresh = "30s"` runs the report again while the page is open, for live data;
  datasets whose `cache` is shorter run again.
- `description` is shown under the title, and on the list of reports.

## Commands

```sh
eagle serve DIR [--listen 127.0.0.1:8080] [--threads 4] [--dev] [--widgets DIR]
eagle check DIR [--run] [--json]
```

- `--dev` reloads open pages when a file in `DIR` changes. A report's errors show on
  its page.
- `eagle check` loads each report with its default params, and with `--run` also runs
  its data and draws each tab of its views, writing what failed. It exits with 1 if
  anything did, so it can run in CI.
- A page needs nothing from the internet: Vega, Vega-Lite and vega-embed, and the
  map's countries, are built into eagle from `assets/vendor`, at vega 6.4.4, vega-lite
  6.5.0 and vega-embed 7.5.0, with `world-110m.json` of vega-datasets 3 and the
  countries' codes of i18n-iso-countries 7.

## Building

With nix:

```sh
nix build                                          # hawk from github:muhmud/hawk
nix build --override-input hawk path:../hawk       # hawk from a local checkout
nix develop                                        # a shell with cargo and the libraries
```

With cargo, eagle builds against hawk in `../hawk`, whose Lua it patches in the same
way; see `[patch.crates-io]` in `Cargo.toml`.
