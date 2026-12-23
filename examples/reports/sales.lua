-- A sales dashboard: headline numbers against the period before, revenue over time,
-- where it came from, and the customers and products behind it.
--
-- Clicking a bar filters by it, and dragging across the revenue chart zooms to the
-- days dragged over.
local sales = source "sales.csv"

local function period(p)
  return p.from or date("2026-01-01"), p.to or date("2026-12-31")
end

-- The sales of the chosen region, channel and category, but for the param named
-- `except`, so that a chart that picks it still shows each of its values.
local function picked(p, except)
  local r = except ~= "region" and p.region or nil
  local c = except ~= "channel" and p.channel or nil
  local k = except ~= "category" and p.category or nil
  return sales:where |(r == nil or region == r) and (c == nil or channel == c) and (k == nil or category == k)|
end

-- The sales that every param chooses.
local function chosen(p, except)
  local first, last = period(p)
  return picked(p, except):where |date(day) >= first and date(day) <= last|
end

local week = |date(day) - days(date(day).weekday - 1)|

return report {
  title = "Sales",
  params = {
    param.date { "from", label = "From", default = "2026-07-01" },
    param.date { "to", label = "To", default = "2026-12-31" },
    param.choice { "region", label = "Region", options = { "Europe", "Americas", "Asia Pacific" } },
    param.choice { "channel", label = "Channel", options = { "web", "store", "partner" } },
    param.choice { "category", label = "Category", options = { "Hardware", "Software", "Services", "Accessories" } },
  },
  format = {
    revenue = "$,.0f",
    avg_order = "$,.2f",
    orders = ",d",
    units = ",d",
  },
  labels = { avg_order = "Average order" },
  data = {
    -- The period's numbers, with their change against as many days before it.
    totals = function(p)
      local first, last = period(p)
      local before = first - (last - first) - days(1)
      return picked(p)
        :where |date(day) >= before and date(day) <= last|
        :select {
          revenue = sum(|qty * price|):where(|date(day) >= first|),
          orders = count():where(|date(day) >= first|),
          units = sum("qty"):where(|date(day) >= first|),
          was_revenue = sum(|qty * price|):where(|date(day) < first|),
          was_orders = count():where(|date(day) < first|),
          was_units = sum("qty"):where(|date(day) < first|),
        }
        :select {
          "revenue", "orders", "units",
          avg_order = |orders > 0 and revenue / orders or nil|,
          revenue_change = |was_revenue > 0 and (revenue - was_revenue) / was_revenue or nil|,
          orders_change = |was_orders > 0 and (orders - was_orders) / was_orders or nil|,
          units_change = |was_units > 0 and (units - was_units) / was_units or nil|,
          avg_change = |orders > 0 and was_orders > 0 and was_revenue > 0
            and (revenue / orders) / (was_revenue / was_orders) - 1 or nil|,
        }
    end,
    weekly = function(p)
      return chosen(p)
        :select { week = week, revenue = sum |qty * price|, orders = count(), units = sum "qty" }
        :select { "week", "revenue", "orders", "units", avg_order = |revenue / orders| }
        :sort { "week" }
    end,
    by_week = function(p)
      return chosen(p, "category")
        :select { week = week, "category", revenue = sum |qty * price| }
        :sort { "week" }
    end,
    by_region = function(p)
      return chosen(p, "region"):select { "region", revenue = sum |qty * price| }:sort { desc "revenue" }
    end,
    by_channel = function(p)
      return chosen(p, "channel"):select { "channel", revenue = sum |qty * price| }:sort { desc "revenue" }
    end,
    by_category = function(p)
      return chosen(p, "category"):select { "category", revenue = sum |qty * price| }:sort { desc "revenue" }
    end,
    by_month = function(p)
      return chosen(p)
        :select { n = |date(day).month|, month = |format(date(day), "%b")|, "country", revenue = sum |qty * price| }
        :sort { "n", desc "revenue" }
    end,
    customers = function(p)
      return chosen(p)
        :select { "customer", "country", orders = count(), revenue = sum |qty * price| }
        :select { "customer", "country", "orders", "revenue", avg_order = |revenue / orders| }
        :sort { desc "revenue" }
        :head(50)
    end,
    products = function(p)
      return chosen(p)
        :select { "product", "category", units = sum "qty", revenue = sum |qty * price| }
        :sort { desc "revenue" }
    end,
  },
  view = {
    row {
      stat { from = "totals", value = "revenue", change = "revenue_change", against = "vs the period before",
             trend = { from = "weekly", x = "week", y = "revenue" } },
      stat { from = "totals", value = "orders", change = "orders_change", against = "vs the period before",
             trend = { from = "weekly", x = "week", y = "orders" } },
      stat { from = "totals", value = "avg_order", change = "avg_change", against = "vs the period before",
             trend = { from = "weekly", x = "week", y = "avg_order" } },
      stat { from = "totals", value = "units", change = "units_change", against = "vs the period before",
             trend = { from = "weekly", x = "week", y = "units" } },
    },
    chart.area {
      from = "by_week", title = "Revenue by week", x = "week", y = "revenue", color = "category",
      brush = { "from", "to" },
    },
    row {
      chart.bar { from = "by_region", title = "Region", x = "revenue", y = "region", pick = "region" },
      chart.bar { from = "by_channel", title = "Channel", x = "revenue", y = "channel", pick = "channel" },
      chart.bar { from = "by_category", title = "Category", x = "revenue", y = "category", pick = "category" },
    },
    chart.heatmap { from = "by_month", title = "Revenue by month and country", x = "month", y = "country", color = "revenue" },
    row {
      grid { from = "customers", title = "Top customers", bars = { "revenue" }, span = 3 },
      grid { from = "products", title = "Products", bars = { "revenue" }, span = 2 },
    },
  },
}
