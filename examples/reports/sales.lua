-- A sales dashboard: headline numbers against the period before, revenue over time,
-- where it came from, and the customers and products behind it.
--
-- Clicking a bar filters by it, shift-clicking adds to the filter, and dragging across
-- the chart over time zooms to the days dragged over.
local sales = source "sales.csv"

-- The sales of the chosen regions, channels and categories, but for the param named
-- `except`, so that a chart that picks it still shows each of its values.
local function picked(p, except)
  local r = except ~= "region" and p.region or nil
  local c = except ~= "channel" and p.channel or nil
  local k = except ~= "category" and p.category or nil
  return sales:where |among(region, r) and among(channel, c) and among(category, k)|
end

-- The sales that every param chooses, in the days of `range`, by default those chosen.
local function chosen(p, except, range)
  range = range or p.when
  local rows = picked(p, except)
  if range then
    local first, last = range.from, range.to
    rows = rows:where |date(day) >= first and date(day) <= last|
  end
  return rows
end

local takings = sum |qty * price|

return report {
  title = "Sales",
  description = "Revenue, orders and units by region, channel and category, from sales.csv.",
  params = {
    param.daterange { "when", label = "Days", today = "2026-12-31", default = { "custom", from = "2026-07-01", to = "2026-12-31" } },
    param.multi { "region", label = "Region", options = { "Europe", "Americas", "Asia Pacific" } },
    param.multi { "channel", label = "Channel", options = { "web", "store", "partner" } },
    param.multi { "category", label = "Category", options = { "Hardware", "Software", "Services", "Accessories" } },
    param.compare { "against", label = "Compare with", default = "period" },
    param.grain { "grain", label = "Group by", default = "week", options = { { "day", "Day" }, { "week", "Week" }, { "month", "Month" } } },
    param.buttons {
      "measure", label = "Measure", default = "revenue", required = true,
      options = { { "revenue", "Revenue" }, { "orders", "Orders" }, { "units", "Units" } },
    },
  },
  format = {
    revenue = "$,.0f",
    amount = "$,.2f",
    avg_order = "$,.2f",
    orders = ",d",
    units = ",d",
  },
  labels = { avg_order = "Average order", at = "Date" },
  data = {
    -- The period's numbers, with their change against the days `against` chooses.
    totals = function(p)
      local now = p.when or { from = date("1900-01-01"), to = date("2999-12-31") }
      local before = shift(p.when, p.against) or { from = date("2999-12-31"), to = date("1900-01-01") }
      local first, last, was_first, was_last = now.from, now.to, before.from, before.to
      return picked(p)
        :where |(date(day) >= first and date(day) <= last) or (date(day) >= was_first and date(day) <= was_last)|
        :select {
          revenue = sum(|qty * price|):where(|date(day) >= first and date(day) <= last|),
          orders = count():where(|date(day) >= first and date(day) <= last|),
          units = sum("qty"):where(|date(day) >= first and date(day) <= last|),
          was_revenue = sum(|qty * price|):where(|date(day) >= was_first and date(day) <= was_last|),
          was_orders = count():where(|date(day) >= was_first and date(day) <= was_last|),
          was_units = sum("qty"):where(|date(day) >= was_first and date(day) <= was_last|),
        }
        :select {
          "revenue", "orders", "units",
          avg_order = |(orders or 0) > 0 and revenue / orders or nil|,
          revenue_change = |(was_revenue or 0) > 0 and (revenue - was_revenue) / was_revenue or nil|,
          orders_change = |(was_orders or 0) > 0 and (orders - was_orders) / was_orders or nil|,
          units_change = |(was_units or 0) > 0 and (units - was_units) / was_units or nil|,
          avg_change = |(orders or 0) > 0 and (was_orders or 0) > 0 and (was_revenue or 0) > 0
            and (revenue / orders) / (was_revenue / was_orders) - 1 or nil|,
        }
    end,
    over_time = function(p)
      local grain = p.grain
      return chosen(p)
        :select { at = |tostring(trunc(date(day), grain))|, revenue = takings, orders = count(), units = sum "qty" }
        :select { "at", "revenue", "orders", "units", avg_order = |revenue / orders| }
        :sort { "at" }
    end,
    by_category = function(p)
      local grain, measure = p.grain, p.measure
      return chosen(p, "category")
        :select { at = |tostring(trunc(date(day), grain))|, "category", revenue = takings, orders = count(), units = sum "qty" }
        :select { "at", "category", [measure] = |r => r[measure]| }
        :sort { "at" }
    end,
    by_region = function(p)
      return chosen(p, "region"):select { "region", revenue = takings }:sort { desc "revenue" }
    end,
    by_category_total = function(p)
      return chosen(p, "category"):select { "category", revenue = takings }:sort { desc "revenue" }
    end,
    by_channel = function(p)
      return chosen(p, "channel"):select { "channel", revenue = takings }:sort { desc "revenue" }
    end,
    by_country = function(p)
      return chosen(p):select { "country", revenue = takings, orders = count() }:sort { desc "revenue" }
    end,
    by_month = function(p)
      return chosen(p)
        :select { n = |date(day).month|, month = |format(date(day), "%b")|, "country", revenue = takings }
        :sort { "n", desc "revenue" }
    end,
    customers = function(p)
      return chosen(p)
        :select { "customer", "country", orders = count(), revenue = takings }
        :select { "customer", "country", "orders", "revenue", avg_order = |revenue / orders| }
        :sort { desc "revenue" }
        :head(50)
    end,
    -- The orders of the customer of a row of `customers`.
    orders_of = dataset {
      function(p, row)
        local who = row.customer
        return chosen(p)
          :where |customer == who|
          :select { "id", "day", "product", "qty", amount = |qty * price| }
          :sort { desc "day" }
      end,
      cache = false,
    },
    products = function(p)
      return chosen(p)
        :select { "product", "category", units = sum "qty", revenue = takings }
        :sort { desc "revenue" }
    end,
    lines = function(p)
      return chosen(p):select { "region", "country", "channel", "category", "product", "qty", revenue = |qty * price| }
    end,
  },
  view = {
    row {
      stat { from = "totals", value = "revenue", change = "revenue_change", against = "vs before",
             trend = { from = "over_time", x = "at", y = "revenue" } },
      stat { from = "totals", value = "orders", change = "orders_change", against = "vs before",
             trend = { from = "over_time", x = "at", y = "orders" } },
      stat { from = "totals", value = "avg_order", change = "avg_change", against = "vs before",
             trend = { from = "over_time", x = "at", y = "avg_order" } },
      stat { from = "totals", value = "units", change = "units_change", against = "vs before",
             trend = { from = "over_time", x = "at", y = "units" } },
    },
    tabs {
      name = "page",
      tab {
        "Overview",
        chart.area {
          from = "by_category", x = "at", y = function(p) return p.measure end, color = "category", brush = "when",
          title = function(p) return string.format("%s by %s", p.measure:gsub("^%l", string.upper), p.grain) end,
        },
        row {
          chart.bar { from = "by_region", title = "Region", x = "revenue", y = "region", pick = "region" },
          chart.pie { from = "by_channel", title = "Channel", x = "channel", y = "revenue", pick = "channel", donut = true, height = 200 },
          chart.bar { from = "by_category_total", title = "Category", x = "revenue", y = "category", pick = "category" },
        },
        chart.heatmap { from = "by_month", title = "Revenue by month and country", x = "month", y = "country", color = "revenue" },
      },
      tab {
        "Customers and products",
        row {
          grid { from = "customers", title = "Top customers", bars = { "revenue" }, span = 3, page = 15,
                 detail = "orders_of", note = "Click a customer for their orders." },
          grid { from = "products", title = "Products", bars = { "revenue" }, totals = true, span = 2 },
        },
      },
      tab {
        "Pivot",
        crosstab {
          from = "lines", title = "Revenue by region and country, across channels",
          rows = { "region", "country", "category" }, columns = { "channel" },
          values = { revenue = "sum", qty = "sum" }, heat = true,
        },
      },
      tab {
        "Map",
        chart.map { from = "by_country", title = "Revenue by country", key = "country", color = "revenue" },
      },
    },
  },
}
