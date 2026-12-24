-- Every built-in control, and a control that this file defines for itself: a drill down
-- from region to country to customer, whose path shows as crumbs.
local sales = source "sales.csv"
local takings = sum |qty * price|

-- A path down `levels`, which a click on a chart's mark goes down and a crumb goes back
-- up. Its value is { level = the column shown, depth = how many levels down, filters =
-- the value chosen at each level above, by column }.
control "drill" {
  read = function(s, c)
    local depth = math.min(#s, #c.levels - 1)
    local filters = {}
    for i = 1, depth do
      filters[c.levels[i]] = s[i]
    end
    return { level = c.levels[depth + 1], depth = depth, filters = filters }
  end,
  render = function(ui, s, c)
    local crumbs = { ui.button { "All", state = {}, pressed = #s == 0 } }
    for i = 1, math.min(#s, #c.levels - 1) do
      crumbs[#crumbs + 1] = ui.button { s[i], state = { table.unpack(s, 1, i) }, pressed = i == #s }
    end
    return ui.group(crumbs)
  end,
  pick = function(s, value, _, c)
    if #s >= #c.levels - 1 then
      return s
    end
    local next = { table.unpack(s) }
    next[#next + 1] = value
    return next
  end,
}

-- The products of each category, for the tree.
local function products()
  local by = {}
  local order = {}
  sales:select { "category", "product", orders = count() }:each(function(row)
    if not by[row.category] then
      by[row.category] = {}
      order[#order + 1] = row.category
    end
    by[row.category][#by[row.category] + 1] = { row.product }
  end)
  local nodes = {}
  for _, category in ipairs(order) do
    nodes[#nodes + 1] = { category, children = by[category] }
  end
  return nodes
end

-- A table of the params' values, as markdown.
local function shown(p)
  local lines = { "| Param | Value |", "|---|---|" }
  local function write(value)
    if type(value) ~= "table" then
      return tostring(value)
    end
    local parts = {}
    for key, each in pairs(value) do
      parts[#parts + 1] = (type(key) == "number" and "" or key .. " = ") .. write(each)
    end
    return "{ " .. table.concat(parts, ", ") .. " }"
  end
  for _, name in ipairs { "when", "grain", "region", "channel", "country", "customer", "least", "share", "top", "products", "tags", "ids", "search", "weekends", "amount", "geo", "extras", "stars" } do
    lines[#lines + 1] = string.format("| `%s` | `%s` |", name, p[name] == nil and "nil" or write(p[name]):gsub("|", "\\|"))
  end
  return table.concat(lines, "\n")
end

return report {
  title = "Controls",
  description = "Each kind of control, with what a report's data is given for it.",
  apply = "button",
  params = {
    param.daterange { "when", label = "Days", today = "2026-12-31", default = "last_quarter" },
    param.grain { "grain", label = "Grain", default = "month" },
    param.choice { "region", label = "Region (select)", options = { "Europe", "Americas", "Asia Pacific" } },
    param.radios { "channel", label = "Channel (radios)", options = { "web", "store", "partner" } },
    -- Its options depend on the region chosen, and a country not among them is dropped.
    param.multi {
      "country", label = "Country (multi, by region)", strict = true,
      options = function(_, p)
        local regions = p.region
        return sales:where |among(region, regions)|:select { "country", orders = count() }:select { "country" }:sort { "country" }
      end,
    },
    -- Its options come from the server as the reader types.
    param.multi {
      "customer", label = "Customer (searched)", source = true,
      options = function(q)
        return sales
          :where |customer:lower():find(q:lower(), 1, true) ~= nil|
          :select { "customer", orders = count() }
          :select { "customer" }
          :sort { "customer" }
          :head(20)
      end,
    },
    param.number { "least", label = "Smallest order", min = 0 },
    param.slider { "share", label = "Share (slider)", min = 0, max = 100, step = 5, default = 50 },
    param.top { "top", label = "Top" },
    param.tree { "products", label = "Products (tree)", nodes = products },
    param.tags { "tags", label = "Tags", options = { "urgent", "renewal", "trial" } },
    param.list { "ids", label = "Order ids (pasted)" },
    param.search { "search", label = "Search", placeholder = "Product…" },
    param.toggle { "weekends", label = "Weekends", text = "Only weekends" },
    param.range { "amount", label = "Order amount (range)", min = 0, max = 5000, step = 50 },
    param.drill { "geo", label = "Drill", levels = { "region", "country", "customer" } },
    param.checks {
      "extras", label = "Shown when the channel is web", options = { "mobile", "desktop" },
      when = function(p) return p.channel == "web" end,
    },
    param.text { "stars", label = "Rating (widget)", render = function(ui, s) return ui.widget { name = "stars", values = s, props = { max = 5 } } end },
  },
  format = { revenue = "$,.0f" },
  data = {
    geo = function(p)
      local level, filters = p.geo.level, p.geo.filters
      local chosen_region, chosen_country = filters.region, filters.country
      return sales
        :where |(chosen_region == nil or region == chosen_region) and (chosen_country == nil or country == chosen_country)|
        :select { geo = level, revenue = takings }
        :sort { desc "revenue" }
        :head(p.top or 1000)
    end,
  },
  view = {
    row {
      chart.bar {
        from = "geo", x = "revenue", y = "geo", pick = "geo", span = 2,
        title = function(p) return "Revenue by " .. p.geo.level .. " (click a bar to drill down)" end,
      },
      text(function(p) return shown(p) end),
    },
  },
}
