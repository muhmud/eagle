-- eagle's names for report files, run once in each engine before any report, then
-- controls.lua, which defines the built-in controls with `control`.
--
--   report    what a report file returns: its title, params, data and view
--   dataset   a function of the params that gives a stream, with options:
--             dataset { function(p) ... end, cache = "5m", timeout = "10s" }
--   control   a kind of param, defined by functions; see the NOTE below
--   param     a param of a kind, by its name: param.choice { "region", options = {...} }
--   state     a param's text from a URL, as a table: its values in order, then its
--             parts by name, e.g. { "custom", from = "2026-01-01", to = "2026-03-31" }
--   ui        the blocks a control draws itself with: ui.select { ... }, ui.input { ... }
--   view      what a page shows: chart.bar { ... }, grid {}, stat {}, text "...",
--             crosstab {}, or row, column, tabs and section of views
--
-- NOTE: a control is a table of functions, which control.rs calls:
--   read(s, c, p)            the value `data` is given, from state `s`; an error is shown
--                            beside the control
--   render(ui, s, c, p)      a tree of `ui` blocks
--   options(q, p)            the choices whose text has `q`, for `choices()`
--   pick(s, value, add, c)   the state once a chart mark of `value` is clicked
--   brush(s, first, last, c) the state once a chart is dragged across from first to last
--   when(p)                  whether the control is shown and read
-- where `c` is the param, which sees its kind's fields, and `p` the values of the params
-- before it. The ui blocks are listed in `BLOCKS` and drawn by control.rs.

function report(spec)
  return spec
end

function dataset(options)
  options.dataset = true
  return options
end

local kinds = {}

param = {}

-- Defines the control `name`, which `param[name]` then makes params of. A control
-- `extends` another, or "base", for the functions it leaves out.
function control(name)
  return function(def)
    local parent = def.extends or (name ~= "base" and "base" or nil)
    if parent and not kinds[parent] then
      error(string.format("control %q extends %q, which is not a control", name, parent), 2)
    end
    def.kind = name
    setmetatable(def, { __index = parent and kinds[parent] or nil })
    kinds[name] = def
    param[name] = function(options)
      if type(options) == "string" then
        options = { options }
      end
      if type(options[1]) ~= "string" then
        error(string.format("a param is named first, as in param.%s { \"name\" }", name), 2)
      end
      options.param = true
      return setmetatable(options, { __index = def })
    end
    return def
  end
end

-- NOTE: kept in step with `block()` in control.rs, which draws these.
local BLOCKS = {
  "input", "select", "multi", "buttons", "radios", "checks", "toggle", "slider", "range",
  "tags", "textarea", "tree", "group", "note", "button", "widget",
}

ui = {}
for _, block in ipairs(BLOCKS) do
  ui[block] = function(options)
    options = options or {}
    options.ui = block
    return options
  end
end

chart = {}
for _, mark in ipairs {
  "bar", "line", "area", "point", "heatmap", "pie", "histogram", "box", "funnel",
  "waterfall", "combo", "map",
} do
  chart[mark] = function(options)
    options.view, options.mark = "chart", mark
    return options
  end
end

for _, view in ipairs { "grid", "stat", "row", "column", "tabs", "tab", "section", "crosstab" } do
  _G[view] = function(options)
    if type(options) == "string" then
      options = { options }
    end
    options = options or {}
    options.view = view
    return options
  end
end

-- A block of markdown, or a function of the params that gives it:
-- text "**Hello**", or text(function(p) return ... end).
function text(body)
  local options = type(body) == "table" and body or { body }
  options.view = "text"
  return options
end

-- Whether the list `values` has `value`; a nil list has every value, so that a param
-- left empty chooses everything: where |among(region, p.region)|.
function among(value, values)
  if values == nil then
    return true
  end
  if type(values) ~= "table" then
    return values == value
  end
  for _, each in ipairs(values) do
    if each == value then
      return true
    end
  end
  return false
end

local function stream(value)
  return type(value) == "userdata" and pcall(function() return value.each end)
end

-- The choices of the param `c`, as { value, label } pairs, from its `options`: a list of
-- text, of pairs, of { value = ..., label = ... }, or of a function(q, p) that gives one
-- of those or a stream, whose first two columns are the value and the label. Those whose
-- label does not have the text `q` are left out.
function choices(c, p, q)
  q = q or ""
  local given = c.options
  if type(given) == "function" then
    given = given(q, p or {})
  end
  local list = {}
  local function add(value, label)
    if value == nil then
      return
    end
    value, label = tostring(value), tostring(label == nil and value or label)
    if q == "" or label:lower():find(q:lower(), 1, true) then
      list[#list + 1] = { value, label }
    end
  end
  if given == nil then
    return list
  elseif stream(given) then
    given:each(function(row) add(row[1], row[2]) end)
  else
    for _, choice in ipairs(given) do
      if type(choice) == "table" then
        add(choice.value or choice[1], choice.label or choice[2])
      else
        add(choice, choice)
      end
    end
  end
  return list
end

-- The day `d` falls in the `grain` of: "day", "week" (from Monday), "month", "quarter"
-- or "year".
function trunc(d, grain)
  if grain == "week" then
    return d - days(d.weekday - 1)
  elseif grain == "month" then
    return date(string.format("%04d-%02d-01", d.year, d.month))
  elseif grain == "quarter" then
    return date(string.format("%04d-%02d-01", d.year, (d.month - 1) // 3 * 3 + 1))
  elseif grain == "year" then
    return date(string.format("%04d-01-01", d.year))
  end
  return d
end

-- The first of the month `months` after the month of `d`.
function months_after(d, months)
  local month = d.year * 12 + d.month - 1 + months
  return date(string.format("%04d-%02d-01", month // 12, month % 12 + 1))
end

-- The range of days to compare `range` with: "period", as many days before it, or
-- "year", the same days a year before.
function shift(range, how)
  if range == nil or how == nil or how == "" or how == "none" then
    return nil
  end
  if how == "year" then
    local function back(d)
      local first = months_after(d, -12)
      return first + days(d.day - 1)
    end
    return { from = back(range.from), to = back(range.to) }
  end
  local length = range.to - range.from + days(1)
  return { from = range.from - length, to = range.to - length }
end

-- The params `values` as a dataset sees them, which calls `read(name)` as each is read,
-- or `read(nil)` if they are all read with `pairs()`.
local function proxy(values, read)
  return setmetatable({}, {
    __index = function(_, name)
      read(name)
      return values[name]
    end,
    __newindex = function()
      error("a dataset cannot change the params", 2)
    end,
    __pairs = function()
      read(nil)
      return next, values, nil
    end,
  })
end

-- `stream` grouped by the columns `by`, with the aggregates of each measure that a pivot
-- adds up: for measure i of `measures`, each { column, how }, the columns "_s<i>" and
-- "_n<i>" for "sum", "avg" and "count", and "_lo<i>" or "_hi<i>" for "min" and "max".
-- NOTE: kept in step with `Parts::leaf()` in pivot.rs, which reads these columns.
local function leaves(stream, by, measures)
  local columns = {}
  for _, name in ipairs(by) do
    columns[#columns + 1] = name
  end
  for i, measure in ipairs(measures) do
    local column, how = measure[1], measure[2]
    if how == "sum" or how == "avg" then
      columns["_s" .. i] = sum(column)
      columns["_n" .. i] = count(column)
    elseif how == "count" then
      columns["_n" .. i] = column == "*" and count() or count(column)
    elseif how == "min" then
      columns["_lo" .. i] = min(column)
    elseif how == "max" then
      columns["_hi" .. i] = max(column)
    else
      error(string.format("a pivot cannot %s %q; it can sum, avg, count, min or max", how, column), 0)
    end
  end
  return stream:select(columns)
end

-- `value` with each function in it replaced by what it gives for the params `p`, so that
-- any option of a view may depend on them: chart.line { x = function(p) return p.grain end }.
local function resolve(value, p, depth)
  depth = depth or 0
  if type(value) == "function" then
    value = value(p)
  end
  if type(value) ~= "table" or getmetatable(value) ~= nil then
    return value
  end
  if depth > 32 then
    error("views are nested at most 32 deep", 0)
  end
  local copy = {}
  for key, each in pairs(value) do
    copy[key] = resolve(each, p, depth + 1)
  end
  return copy
end

return { proxy = proxy, leaves = leaves, ui = ui, choices = choices, resolve = resolve }
