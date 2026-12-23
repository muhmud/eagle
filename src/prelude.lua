-- eagle's names for report files, run once in each engine before any report.
--
--   report   what a report file returns: its title, params, data and view
--   param    a value the reader chooses, by its kind: param.number { "least", default = 5 }
--   view     how rows are shown: chart.bar { x = "country", y = "revenue" }, grid {},
--            stat { value = "revenue" }, or row { ... } of views side by side
--
-- NOTE: the kinds of `param` and the views have to match `Kind` and `view()` in
-- report.rs, which reads the tables these make.

function report(spec)
  return spec
end

param = {}
for _, kind in ipairs { "text", "number", "date", "choice" } do
  param[kind] = function(options)
    options.kind = kind
    return options
  end
end

chart = {}
for _, mark in ipairs { "bar", "line", "area", "point", "heatmap" } do
  chart[mark] = function(options)
    options.view, options.mark = "chart", mark
    return options
  end
end

for _, view in ipairs { "grid", "stat", "row" } do
  _G[view] = function(options)
    options = options or {}
    options.view = view
    return options
  end
end

-- The value of a param of `kind` whose text is `text`, as a report's `data` is given
-- it. Empty text is nil.
local function read(kind, text)
  if text == "" then
    return nil
  end
  if kind == "number" then
    return tonumber(text) or error(string.format("%q is not a number", text), 0)
  end
  if kind == "date" then
    local read, day = pcall(date, text)
    return read and day or error(string.format("%q is not a date", text), 0)
  end
  return text
end

return { read = read }
