-- eagle's names for report files, run once in each engine before any report.
--
--   report   what a report file returns: its title, params, data and view
--   param    a value the reader chooses, by its kind: param.number { "least", default = 5 }
--   view     how rows are shown: chart.bar { x = "country", y = "revenue" } or grid {}
--
-- NOTE: the kinds of `param` and the views have to match `Kind` and `View` in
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
for _, mark in ipairs { "bar", "line", "area", "point" } do
  chart[mark] = function(options)
    options.view, options.mark = "chart", mark
    return options
  end
end

function grid(options)
  options = options or {}
  options.view = "grid"
  return options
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
    return date(text)
  end
  return text
end

return { read = read }
