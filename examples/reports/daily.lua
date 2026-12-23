-- Revenue each day, by product.
return report {
  title = "Daily revenue",
  data = function()
    return source("orders.csv")
      :select { "day", "product", revenue = sum |qty * price| }
      :sort { "day" }
  end,
  view = {
    chart.line { x = "day", y = "revenue", color = "product" },
    grid {},
  },
}
