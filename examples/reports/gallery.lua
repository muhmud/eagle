-- A chart of each kind, on the sales of sales.csv.
local sales = source "sales.csv"
local takings = sum |qty * price|

-- What each month was meant to bring in.
local budget = { 120000, 120000, 130000, 130000, 140000, 140000, 150000, 150000, 160000, 160000, 170000, 180000 }

-- Where some customers are, by country.
local places = {
  { city = "London", country = "uk", lat = 51.51, lon = -0.13 },
  { city = "New York", country = "us", lat = 40.71, lon = -74.01 },
  { city = "São Paulo", country = "br", lat = -23.55, lon = -46.63 },
  { city = "Berlin", country = "de", lat = 52.52, lon = 13.40 },
  { city = "Tokyo", country = "jp", lat = 35.68, lon = 139.69 },
  { city = "Madrid", country = "es", lat = 40.42, lon = -3.70 },
  { city = "Paris", country = "fr", lat = 48.86, lon = 2.35 },
  { city = "Mumbai", country = "in", lat = 19.08, lon = 72.88 },
  { city = "Toronto", country = "ca", lat = 43.65, lon = -79.38 },
}

return report {
  title = "Chart gallery",
  description = "One chart of each kind that eagle draws, on the sales of 2026.",
  params = {
    param.multi { "region", label = "Region", options = { "Europe", "Americas", "Asia Pacific" } },
  },
  format = { revenue = "$,.0f", amount = "$,.0f", budget = "$,.0f", change = "$,.0f", users = ",d", orders = ",d" },
  data = {
    lines = dataset {
      function(p)
        local regions = p.region
        return sales:where |among(region, regions)|:select { "region", "channel", "category", "country", amount = |qty * price| }
      end,
      rows = 5000,
    },
    by_channel = function(p)
      local regions = p.region
      return sales:where |among(region, regions)|:select { "channel", revenue = takings }:sort { desc "revenue" }
    end,
    by_month = function(p)
      local regions = p.region
      return sales:where |among(region, regions)|
        :select { n = |date(day).month|, month = |format(date(day), "%b")|, revenue = takings }
        :sort { "n" }
        :select { "month", "revenue", budget = |budget[n]| }
    end,
    shares = function(p)
      local regions = p.region
      return sales:where |among(region, regions)|
        :select { month = |format(date(day), "%m %b")|, "channel", revenue = takings }
        :sort { "month" }
        :select { month = |month:sub(4)|, "channel", "revenue" }
    end,
    customers = function(p)
      local regions = p.region
      return sales:where |among(region, regions)|
        :select { "customer", "region", orders = count(), units = sum "qty", revenue = takings }
    end,
    weekly = function(p)
      local regions = p.region
      return sales:where |among(region, regions)|
        :select { week = |tostring(trunc(date(day), "week"))|, "region", revenue = takings }
        :sort { "week" }
    end,
    -- The change in each category's revenue from the first half of the year to the second.
    halves = function(p)
      local regions = p.region
      return sales:where |among(region, regions)|
        :select { "category", change = sum(|qty * price * (date(day).month > 6 and 1 or -1)|) }
        :sort { desc "change" }
    end,
    funnel = function()
      return from {
        { stage = "Visited", users = 48210 },
        { stage = "Viewed a product", users = 22630 },
        { stage = "Added to basket", users = 7410 },
        { stage = "Checked out", users = 3120 },
        { stage = "Paid", users = 2138 },
      }
    end,
    places = function(p)
      local regions = p.region
      local by = {}
      sales:where |among(region, regions)|:select { "country", revenue = takings }:each(function(row) by[row.country] = row.revenue end)
      local rows = {}
      for _, place in ipairs(places) do
        rows[#rows + 1] = { city = place.city, lat = place.lat, lon = place.lon, revenue = by[place.country] or 0 }
      end
      return from(rows)
    end,
  },
  view = {
    text [[
Each chart below is one line of Lua. **Click** a slice of the pie or a box to filter by its
region or channel; the gallery's other charts follow.
]],
    row {
      chart.pie { from = "by_channel", title = "Pie", x = "channel", y = "revenue" },
      chart.histogram { from = "lines", title = "Histogram of order amounts", x = "amount", bins = 40 },
      chart.box { from = "lines", title = "Box plot of order amounts", x = "region", y = "amount", pick = "region" },
    },
    row {
      chart.combo { from = "by_month", title = "Combo: revenue against budget", x = "month", y = "revenue", line = "budget" },
      chart.bar {
        from = "shares", title = "Stacked to 100%", x = "month", y = "revenue", color = "channel", stack = "normalize",
      },
    },
    row {
      chart.point {
        from = "customers", title = "Bubbles with a trend line", x = "orders", y = "revenue", size = "units",
        color = "region", trend = true,
      },
      chart.line {
        from = "by_month", title = "Reference line", x = "month", y = "revenue",
        rules = { { y = 150000, label = "Target" } },
      },
    },
    row {
      chart.funnel { from = "funnel", title = "Funnel", x = "stage", y = "users" },
      chart.waterfall { from = "halves", title = "Waterfall: second half against first", x = "category", y = "change", total = "Net change" },
    },
    chart.line { from = "weekly", title = "Small multiples", x = "week", y = "revenue", facet = "region", height = 140 },
    chart.map { from = "places", title = "Points on a map", lat = "lat", lon = "lon", size = "revenue", key = "city" },
    section {
      "About this data",
      closed = true,
      text "The sales are made up by `gen/sales.py`; the funnel and the places are written in the report.",
    },
  },
}
