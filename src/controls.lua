-- The built-in controls, each made with `control` as a report or an agent would make
-- its own; see the NOTE in prelude.lua for what each function is given.

-- The functions every control has unless it says otherwise: one value of text, drawn as
-- a text box, which a click on a chart mark sets or clears.
control "base" {
  read = function(s)
    return s[1]
  end,
  render = function(ui, s, c)
    return ui.input { type = "text", value = s[1], placeholder = c.placeholder }
  end,
  pick = function(s, value, add, c)
    if not c.multiple then
      return s[1] == value and {} or { value }
    end
    local next, found = {}, false
    for _, each in ipairs(s) do
      if each == value then
        found = true
      elseif add then
        next[#next + 1] = each
      end
    end
    if not found then
      next[#next + 1] = value
    end
    if found and not add and #s > 1 then
      return { value }
    end
    return next
  end,
}

control "text" {}

control "search" {
  render = function(ui, s, c)
    return ui.input { type = "search", value = s[1], placeholder = c.placeholder or "Search", live = true }
  end,
}

local function number(text, c)
  local value = tonumber(text) or error(string.format("%q is not a number", text), 0)
  if c.min and value < c.min then
    error(string.format("%s is less than %s", text, c.min), 0)
  end
  if c.max and value > c.max then
    error(string.format("%s is more than %s", text, c.max), 0)
  end
  return value
end

control "number" {
  read = function(s, c)
    return s[1] and number(s[1], c)
  end,
  render = function(ui, s, c)
    return ui.input { type = "number", value = s[1], min = c.min, max = c.max, step = c.step or "any" }
  end,
}

local function day(text)
  local read, value = pcall(date, text)
  return read and value or error(string.format("%q is not a date", text), 0)
end

control "date" {
  read = function(s)
    return s[1] and day(s[1])
  end,
  render = function(ui, s, c)
    return ui.input { type = "date", value = s[1], min = c.min, max = c.max }
  end,
}

-- A value of `options`; or with `multiple`, a list of them, which is nil if none is
-- chosen. `strict` drops values that are not among the options. `style` draws it as
-- "select", "buttons", "radios" or "checks".
control "choice" {
  read = function(s, c, p)
    local values = {}
    local known
    if c.strict then
      known = {}
      for _, choice in ipairs(choices(c, p)) do
        known[choice[1]] = true
      end
    end
    for _, value in ipairs(s) do
      if not known or known[value] then
        values[#values + 1] = value
      end
    end
    if c.multiple then
      return #values > 0 and values or nil
    end
    return values[1]
  end,
  render = function(ui, s, c, p)
    local style = c.style or (c.multiple and "multi" or "select")
    local options = (style == "multi" and c.source) and {} or choices(c, p)
    return ui[style] {
      values = s,
      options = options,
      multiple = c.multiple,
      blank = not c.required and (c.all or "All") or nil,
      search = c.search,
      source = style == "multi" and c.source or nil,
    }
  end,
}

control "multi" { extends = "choice", multiple = true }
control "buttons" { extends = "choice", style = "buttons" }
control "radios" { extends = "choice", style = "radios" }
control "checks" { extends = "choice", style = "checks", multiple = true }

-- The top n: buttons of counts, and "All", whose value is nil.
control "top" {
  extends = "choice",
  style = "buttons",
  options = { 5, 10, 25, 50 },
  read = function(s, c)
    return s[1] and number(s[1], c)
  end,
}

-- True or false, drawn as a switch with the text `text`.
control "toggle" {
  read = function(s)
    return s[1] == "1"
  end,
  render = function(ui, s, c)
    return ui.toggle { checked = s[1] == "1", text = c.text }
  end,
}

control "slider" {
  read = function(s, c)
    return s[1] and number(s[1], c)
  end,
  render = function(ui, s, c)
    return ui.slider { value = s[1] or c.min, min = c.min or 0, max = c.max or 100, step = c.step or 1 }
  end,
}

-- A range of numbers, { from = ..., to = ... }, drawn as a slider of two handles, which
-- dragging across a chart's numbers sets.
control "range" {
  read = function(s, c)
    if not s[1] then
      return nil
    end
    return { from = number(s[1], c), to = number(s[2] or s[1], c) }
  end,
  render = function(ui, s, c)
    return ui.range { values = s, min = c.min or 0, max = c.max or 100, step = c.step or 1 }
  end,
  brush = function(s, first, last)
    return { first, last }
  end,
}

-- Any number of values of text, typed as tags, with `options` suggested.
control "tags" {
  read = function(s)
    return #s > 0 and { table.unpack(s) } or nil
  end,
  render = function(ui, s, c, p)
    return ui.tags { values = s, options = c.source and {} or choices(c, p), source = c.source }
  end,
}

-- A list pasted or typed, split at commas, spaces and new lines: ids to look up.
control "list" {
  read = function(s)
    local values = {}
    for value in (s[1] or ""):gmatch("[^,%s]+") do
      values[#values + 1] = value
    end
    return #values > 0 and values or nil
  end,
  render = function(ui, s, c)
    return ui.textarea { value = s[1], rows = c.rows or 3, placeholder = c.placeholder or "One per line, or separated by commas" }
  end,
}

-- Values from a hierarchy of `nodes`, each { value, label, children = { ... } }, or of
-- a function(p) that gives them. A list, or nil if none is chosen.
control "tree" {
  read = function(s)
    return #s > 0 and { table.unpack(s) } or nil
  end,
  render = function(ui, s, c, p)
    local nodes = c.nodes
    if type(nodes) == "function" then
      nodes = nodes(p)
    end
    return ui.tree { values = s, nodes = nodes or {}, multiple = c.multiple ~= false }
  end,
}

local PRESETS = {
  { "today", "Today" },
  { "yesterday", "Yesterday" },
  { "last_7d", "Last 7 days" },
  { "last_30d", "Last 30 days" },
  { "last_90d", "Last 90 days" },
  { "this_week", "This week" },
  { "last_week", "Last week" },
  { "mtd", "Month to date" },
  { "last_month", "Last month" },
  { "qtd", "Quarter to date" },
  { "last_quarter", "Last quarter" },
  { "ytd", "Year to date" },
  { "last_year", "Last year" },
  { "last_12m", "Last 12 months" },
  { "all", "All time" },
  { "custom", "Custom" },
}

-- The days of the preset `name`, counted back from `today`.
local function preset(name, today)
  local one = days(1)
  local week = today - days(today.weekday - 1)
  local month = trunc(today, "month")
  local quarter = trunc(today, "quarter")
  local year = trunc(today, "year")
  local ranges = {
    today = { today, today },
    yesterday = { today - one, today - one },
    last_7d = { today - days(6), today },
    last_30d = { today - days(29), today },
    last_90d = { today - days(89), today },
    this_week = { week, today },
    last_week = { week - days(7), week - one },
    mtd = { month, today },
    last_month = { months_after(month, -1), month - one },
    qtd = { quarter, today },
    last_quarter = { months_after(quarter, -3), quarter - one },
    ytd = { year, today },
    last_year = { months_after(year, -12), year - one },
    last_12m = { months_after(month, -11), today },
  }
  local range = ranges[name]
  return range and { from = range[1], to = range[2], preset = name }
end

-- A range of days, { from = ..., to = ..., preset = ... }, chosen from presets counted
-- back from `today`, which is the day eagle runs unless given, or "custom" days. "all"
-- is nil. Dragging across a chart's days sets custom days.
control "daterange" {
  read = function(s, c)
    local name = s[1] or "all"
    if name == "all" then
      return nil
    end
    if name == "custom" then
      if not s.from and not s.to then
        return nil
      end
      local from, to = s.from and day(s.from), s.to and day(s.to)
      return { from = from or to, to = to or from, preset = "custom" }
    end
    local today = c.today and day(c.today) or day(os.date("%Y-%m-%d"))
    return preset(name, today) or error(string.format("%q is not a range of days", name), 0)
  end,
  render = function(ui, s, c)
    local shown = {}
    for _, each in ipairs(c.presets or PRESETS) do
      shown[#shown + 1] = type(each) == "table" and each or { each, each }
    end
    local blocks = { ui.select { values = { s[1] or "all" }, options = shown } }
    if s[1] == "custom" then
      blocks[#blocks + 1] = ui.input { part = "from", type = "date", value = s.from }
      blocks[#blocks + 1] = ui.input { part = "to", type = "date", value = s.to }
    end
    return ui.group(blocks)
  end,
  brush = function(s, first, last)
    return { "custom", from = first, to = last }
  end,
}

-- The grain of time to group by: "day", "week", "month", "quarter" or "year".
control "grain" {
  extends = "choice",
  style = "buttons",
  required = true,
  options = { { "day", "Day" }, { "week", "Week" }, { "month", "Month" }, { "quarter", "Quarter" }, { "year", "Year" } },
}

-- What to compare a range of days with: "period", the days before it, or "year", the
-- same days a year before; see `shift()`. Nil compares with nothing.
control "compare" {
  extends = "choice",
  options = { { "period", "Previous period" }, { "year", "Previous year" } },
  all = "No comparison",
}
