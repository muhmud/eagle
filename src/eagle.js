// Draws the charts of a report's page and makes them, its grids and its form
// interactive. page.rs writes what this reads:
//
//   data-spec      a chart's Vega-Lite spec, drawn with the theme's config
//   data-pick      the param that a click on a mark of the chart sets, to the mark's
//                  value of the column of the same name; a second click clears it
//   data-brush     "first,last": the date params that dragging across the chart sets
//   data-default   a param's default, which Reset puts back
//   data-value     a cell's number, which its column sorts by
//
// Setting params submits the form, which htmx sends for new results.

(() => {
  // NOTE: kept in step with the colours of eagle.css. The series colours pass
  // colour-blind checks in this order, so neighbours stay apart; keep it.
  const themes = {
    light: {
      surface: "#ffffff", ink: "#191919", ink2: "#666666", grid: "#e7e7e7", axis: "#c2c2c2",
      series: ["#257de0", "#f47230", "#00b894", "#f2a600", "#ee7fac", "#008a17", "#6a4ce2", "#ec4647"],
      ramp: ["#cce3fd", "#9dc8f7", "#6aabf1", "#338ced", "#2370cd", "#1757ac", "#0e3d7e"],
    },
    dark: {
      surface: "#191919", ink: "#efefef", ink2: "#9c9c9c", grid: "#303030", axis: "#474747",
      series: ["#338ced", "#e76624", "#00a888", "#d28e05", "#e24d8b", "#0aac23", "#9887ef", "#eb6263"],
      ramp: ["#0e3d7e", "#1757ac", "#2370cd", "#338ced", "#6aabf1", "#9dc8f7", "#cce3fd"],
    },
  };
  const theme = matchMedia("(prefers-color-scheme: dark)").matches ? themes.dark : themes.light;
  const font = 'system-ui, -apple-system, "Segoe UI", sans-serif';
  const config = {
    background: "transparent",
    font,
    padding: { top: 4, right: 4, bottom: 4, left: 4 },
    view: { stroke: null },
    axis: {
      labelColor: theme.ink2, titleColor: theme.ink2, labelFontSize: 11, titleFontSize: 11,
      titleFontWeight: "normal", gridColor: theme.grid, domainColor: theme.axis, tickColor: theme.axis,
      labelPadding: 6, titlePadding: 10,
    },
    axisBand: { grid: false, ticks: false, labelAngle: 0 },
    axisTemporal: { grid: false },
    axisQuantitative: { domain: false, ticks: false, tickCount: 5 },
    legend: {
      orient: "top", labelColor: theme.ink2, titleColor: theme.ink2, labelFontSize: 11,
      titleFontSize: 11, titleFontWeight: "normal", symbolType: "circle", symbolSize: 80, offset: 4,
      gradientLength: 280, labelOverlap: "greedy",
    },
    range: { category: theme.series, heatmap: theme.ramp, ramp: theme.ramp },
    mark: { color: theme.series[0] },
    bar: { stroke: theme.surface, strokeWidth: 1 },
    line: { strokeWidth: 2, strokeCap: "round", strokeJoin: "round" },
    point: { stroke: theme.surface, strokeWidth: 2 },
    rect: { stroke: theme.surface, strokeWidth: 2, cornerRadius: 3 },
    rule: { color: theme.ink2 },
  };

  const form = () => document.querySelector("form.params");

  // Sets the param `name` to `value`, and gives whether the page has it.
  function set(name, value) {
    const input = form()?.elements[name];
    if (!input) return false;
    if (input.tagName === "SELECT" && value !== "" && ![...input.options].some((option) => option.value === value)) {
      input.add(new Option(value, value));
    }
    input.value = value;
    return true;
  }

  function submit() {
    form()?.requestSubmit();
  }

  // Sets the params named, or every param, back to its default.
  function reset(names) {
    for (const input of form()?.querySelectorAll("[data-default]") ?? []) {
      if (!names || names.includes(input.name)) input.value = input.dataset.default;
    }
  }

  // The day of a time Vega gives, which is a Date or milliseconds, read in UTC as the
  // charts are.
  const day = (time) => new Date(time).toISOString().slice(0, 10);

  async function draw(element) {
    element.dataset.drawn = "";
    const spec = JSON.parse(element.dataset.spec);
    spec.config = config;
    const { view } = await vegaEmbed(element, spec, { actions: false, renderer: "svg", logLevel: vega.Error });
    const pick = element.dataset.pick;
    if (pick) {
      view.addEventListener("click", (_, item) => {
        const value = item?.datum?.[pick];
        if (value === undefined || value === null) return;
        const current = form()?.elements[pick]?.value;
        if (set(pick, current === String(value) ? "" : String(value))) submit();
      });
    }
    const brush = element.dataset.brush;
    if (brush) {
      const [first, last] = brush.split(",");
      let range = null;
      view.addSignalListener("brush", (_, value) => {
        const extent = Object.values(value ?? {})[0];
        range = extent?.length === 2 ? extent : null;
      });
      element.addEventListener("pointerdown", () => {
        addEventListener(
          "pointerup",
          () => {
            if (!range) return;
            const [from, to] = range;
            range = null;
            set(first, day(from));
            set(last, day(to));
            submit();
          },
          { once: true },
        );
      });
      element.addEventListener("dblclick", () => {
        reset([first, last]);
        submit();
      });
    }
  }

  function drawAll(root) {
    for (const element of root.querySelectorAll(".chart[data-spec]:not([data-drawn])")) {
      draw(element).catch((error) => {
        element.textContent = `This chart could not be drawn: ${error.message}`;
        element.className = "error";
      });
    }
  }

  // Sorts the rows of the heading's table by its column, descending first for numbers.
  function sort(heading) {
    const table = heading.closest("table");
    const column = [...heading.parentElement.children].indexOf(heading);
    const numeric = heading.classList.contains("number");
    const order = heading.getAttribute("aria-sort");
    const descending = order ? order === "ascending" : numeric;
    for (const other of heading.parentElement.children) other.removeAttribute("aria-sort");
    heading.setAttribute("aria-sort", descending ? "descending" : "ascending");
    const key = (row) => {
      const cell = row.children[column];
      return numeric ? Number(cell?.dataset.value ?? -Infinity) : (cell?.textContent ?? "");
    };
    const body = table.tBodies[0];
    const rows = [...body.rows].sort((a, b) => {
      const [x, y] = [key(a), key(b)];
      const order = numeric ? x - y : x.localeCompare(y, undefined, { numeric: true });
      return descending ? -order : order;
    });
    body.append(...rows);
  }

  document.addEventListener("DOMContentLoaded", () => drawAll(document));
  document.addEventListener("htmx:afterSwap", (event) => drawAll(event.detail.target));
  document.addEventListener("click", (event) => {
    const heading = event.target.closest("table.grid th");
    if (heading) return sort(heading);
    if (event.target.closest("form.params button.reset")) {
      reset();
      submit();
    }
  });
})();
