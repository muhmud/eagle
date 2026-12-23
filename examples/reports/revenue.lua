-- Revenue by country, for the orders since a day, of one product or of all.
local orders = source "orders.csv"

return report {
  title = "Revenue by country",
  params = {
    param.date { "since", label = "Since", default = "2026-11-01" },
    param.choice { "product", label = "Product", options = { "widget", "gadget", "gizmo" } },
    param.number { "least", label = "Smallest order", default = 0 },
  },
  data = function(p)
    local since, chosen, least = p.since, p.product, p.least or 0
    return orders
      :where |date(day) >= since and (chosen == nil or product == chosen) and qty * price >= least|
      :select { "country", revenue = sum |qty * price|, orders = count() }
      :sort { desc "revenue" }
  end,
  view = {
    chart.bar { x = "country", y = "revenue", title = "Revenue" },
    grid { title = "By country" },
  },
}
