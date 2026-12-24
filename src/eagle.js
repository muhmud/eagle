// Draws the charts of a report's page, and makes its controls and views interactive.
// page.rs and control.rs write what this reads:
//
//   data-spec      a chart's Vega-Lite spec, drawn with the theme's config
//   data-pick      the param that a click on a mark of the chart picks the mark's value
//                  of the column of the same name for; shift adds it to those picked
//   data-brush     the param that dragging across the chart's x sets
//   data-time      that the chart's x is days, which a brush sends as days
//   data-link      a URL that a click on a mark goes to, with {column} filled from it
//   data-detail    the URL of the rows behind a mark or row, given it as _row
//   data-row       on a grid's row, the row as JSON, for its grid's data-detail
//   data-rows      on a button, the URL of a view's rows, for the drawer
//   data-key       where a view is among the views; data-hash, a hash of its HTML
//   data-name      the param of a control, or of a block of it
//   data-target    on a button.set, the param it sets to data-state, a JSON list
//   data-apply     on the form, "button" if changes wait for Apply
//   data-refresh   on the views, how often in ms to run the report again
//   data-page      on a grid, how many rows a page of it shows
//   data-value     a cell's number, which its column sorts by
//
// A change to a control sends the form, and a click on a chart an event with it, as a
// query that the server answers with the controls and views again, and the URL of the
// params; see control.rs. Views whose hash is unchanged are kept as they were.
//
// NOTE: a widget, <eagle-NAME>, keeps hidden inputs of its param's name in it with its
// values, from its data-values, and sends a "change" event that bubbles when they change.

(() => {
  // NOTE: kept in step with the colours of eagle.css. The series colours pass
  // colour-blind checks in this order, so neighbours stay apart; keep it.
  const themes = {
    light: {
      surface: "#ffffff", ink: "#191919", ink2: "#666666", grid: "#e7e7e7", axis: "#c2c2c2", land: "#eceef1",
      series: ["#257de0", "#f47230", "#00b894", "#f2a600", "#ee7fac", "#008a17", "#6a4ce2", "#ec4647"],
      ramp: ["#cce3fd", "#9dc8f7", "#6aabf1", "#338ced", "#2370cd", "#1757ac", "#0e3d7e"],
    },
    dark: {
      surface: "#191919", ink: "#efefef", ink2: "#9c9c9c", grid: "#303030", axis: "#474747", land: "#262626",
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
    axisPoint: { grid: false, ticks: false, labelAngle: 0 },
    axisTemporal: { grid: false },
    axisQuantitative: { domain: false, ticks: false, tickCount: 5 },
    legend: {
      orient: "top", labelColor: theme.ink2, titleColor: theme.ink2, labelFontSize: 11,
      titleFontSize: 11, titleFontWeight: "normal", symbolType: "circle", symbolSize: 80, offset: 4,
      gradientLength: 280, labelOverlap: "greedy", symbolFillColor: theme.ink2,
    },
    header: { labelColor: theme.ink2, labelFontSize: 11, titleColor: theme.ink2 },
    // `diverge` colours a waterfall's increases, decreases and total.
    range: { category: theme.series, heatmap: theme.ramp, ramp: theme.ramp, diverge: [theme.series[0], theme.series[1], theme.ink2] },
    mark: { color: theme.series[0] },
    bar: { stroke: theme.surface, strokeWidth: 1 },
    arc: { stroke: theme.surface, strokeWidth: 2 },
    line: { strokeWidth: 2, strokeCap: "round", strokeJoin: "round" },
    point: { stroke: theme.surface, strokeWidth: 2 },
    rect: { stroke: theme.surface, strokeWidth: 2, cornerRadius: 3 },
    rule: { color: theme.ink2 },
    text: { color: theme.ink },
    geoshape: { fill: theme.land, stroke: theme.surface, strokeWidth: 0.5 },
    boxplot: { median: { color: theme.surface }, rule: { color: theme.ink2 } },
  };

  const form = () => document.querySelector("form.controls");
  const views = () => document.querySelector("#views");

  // Runs `work` once calls to the function it gives stop for `wait` ms.
  function settle(work, wait) {
    let timer;
    return (...args) => {
      clearTimeout(timer);
      timer = setTimeout(() => work(...args), wait);
    };
  }

  // ---- Asking the server for the page again ----

  let running = null;

  // The query of the form's params, with `extra` added.
  function query(extra = {}) {
    const params = new URLSearchParams();
    const element = form();
    if (element) for (const [key, value] of new FormData(element)) params.append(key, value);
    for (const [key, value] of Object.entries(extra)) params.set(key, value);
    return params;
  }

  // Asks for the controls and views for `params`, and swaps them in; `push` adds the URL
  // the server gives to the history.
  async function load(params, { push = true } = {}) {
    running?.abort();
    const controller = new AbortController();
    running = controller;
    document.body.classList.add("busy");
    try {
      const path = form()?.getAttribute("action") ?? location.pathname;
      const response = await fetch(`${path}?${params}`, { headers: { "x-eagle": "partial" }, signal: controller.signal });
      const html = await response.text();
      if (controller.signal.aborted) return;
      swap(html);
      const url = response.headers.get("x-eagle-url");
      if (push && url && url !== location.pathname + location.search) history.pushState(null, "", url);
    } catch (error) {
      if (error.name !== "AbortError") console.error(error);
    } finally {
      if (running === controller) {
        running = null;
        document.body.classList.remove("busy");
      }
    }
  }

  function submit(extra) {
    return load(query(extra));
  }

  function send(event) {
    return submit(Object.fromEntries(Object.entries(event).map(([key, value]) => [`_${key}`, value])));
  }

  // Puts in the controls and views of `html`, keeping each of the page's own whose hash
  // is unchanged, and any control being typed in.
  function swap(html) {
    const template = document.createElement("template");
    template.innerHTML = html;
    const controls = template.content.querySelector("#controls");
    const old = form();
    if (controls && old) {
      for (const control of [...controls.querySelectorAll(".control[data-name]")]) {
        const kept = old.querySelector(`.control[data-name="${CSS.escape(control.dataset.name)}"]`);
        if (!kept) continue;
        const typing = kept.contains(document.activeElement) && document.activeElement.matches("input[type=text], input[type=search], textarea, input.filter, input.entry");
        if (kept.dataset.hash === control.dataset.hash || typing) {
          control.replaceWith(kept);
        } else {
          const open = kept.querySelector("details[open]");
          if (open) control.querySelector("details")?.setAttribute("open", "");
        }
      }
      old.replaceWith(controls);
      ready(controls);
    }
    const fresh = template.content.querySelector("#views");
    const current = views();
    if (fresh && current) {
      const known = new Map([...current.querySelectorAll("[data-key]")].map((element) => [element.dataset.key, element]));
      for (const element of [...fresh.querySelectorAll("[data-key]")]) {
        if (!fresh.contains(element)) continue;
        const kept = known.get(element.dataset.key);
        if (kept && kept.dataset.hash === element.dataset.hash) element.replaceWith(kept);
      }
      current.replaceWith(fresh);
      drawAll(fresh);
      refresh();
    }
  }

  // ---- Charts ----

  // The day of a time Vega gives, which is a Date or milliseconds, read in UTC as the
  // charts are.
  const day = (time) => new Date(time).toISOString().slice(0, 10);

  // `template` with each {column} filled from `row`.
  const fill = (template, row) => template.replace(/\{([^}]+)\}/g, (_, column) => encodeURIComponent(row?.[column] ?? ""));

  // The row a mark of a chart was drawn from, without the fields Vega adds.
  function row(datum) {
    const own = {};
    for (const [key, value] of Object.entries(datum ?? {})) {
      if (!key.startsWith("_") && !key.startsWith("Symbol") && typeof value !== "object") own[key] = value;
    }
    return own;
  }

  async function draw(element) {
    element.dataset.drawn = "";
    const spec = JSON.parse(element.dataset.spec);
    spec.config = config;
    const { view } = await vegaEmbed(element, spec, { actions: false, renderer: "svg", logLevel: vega.Error });
    const { pick, link, detail, brush } = element.dataset;
    if (pick || link || detail) {
      view.addEventListener("click", (event, item) => {
        const datum = item?.datum;
        if (!datum) return;
        if (pick) {
          const value = datum[pick];
          if (value === undefined || value === null) return;
          send({ event: "pick", target: pick, value: String(value), add: event.shiftKey || event.metaKey || event.ctrlKey ? "1" : "" });
        } else if (link) {
          location.href = fill(link, datum);
        } else if (detail) {
          drawer(element.dataset.title ?? "Rows", `${detail}${detail.includes("?") ? "&" : "?"}_row=${encodeURIComponent(JSON.stringify(row(datum)))}`);
        }
      });
    }
    if (brush) {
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
            const write = (value) => ("time" in element.dataset ? day(value) : String(Math.round(value * 1000) / 1000));
            send({ event: "brush", target: brush, from: write(from), to: write(to) });
          },
          { once: true },
        );
      });
      element.addEventListener("dblclick", () => send({ event: "brush", target: brush, from: "" }));
    }
  }

  function drawAll(root) {
    for (const element of root.querySelectorAll(".chart[data-spec]:not([data-drawn])")) {
      draw(element).catch((error) => {
        element.textContent = `This chart could not be drawn: ${error.message}`;
        element.className = "error";
      });
    }
    for (const table of root.querySelectorAll("table[data-page]:not([data-paged])")) page(table, 0);
  }

  // ---- Grids and pivots ----

  // Sorts the rows of the heading's table by its column, descending first for numbers.
  function sort(heading) {
    const table = heading.closest("table");
    if (table.classList.contains("pivot")) return;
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
    if (table.dataset.page) page(table, 0);
  }

  // Shows page `number` of a grid's rows, with buttons to the others.
  function page(table, number) {
    table.dataset.paged = "";
    const size = Number(table.dataset.page);
    const rows = [...table.tBodies[0].rows];
    const pages = Math.max(1, Math.ceil(rows.length / size));
    number = Math.min(Math.max(number, 0), pages - 1);
    rows.forEach((row, place) => (row.hidden = Math.floor(place / size) !== number));
    let pager = table.parentElement.nextElementSibling;
    if (!pager?.classList.contains("pager")) {
      pager = document.createElement("div");
      pager.className = "pager";
      table.parentElement.after(pager);
    }
    pager.hidden = pages === 1;
    pager.replaceChildren();
    const button = (text, to, disabled) => {
      const element = document.createElement("button");
      element.type = "button";
      element.textContent = text;
      element.disabled = disabled;
      element.addEventListener("click", () => page(table, to));
      return element;
    };
    const status = document.createElement("span");
    status.textContent = `${number * size + 1}–${Math.min(rows.length, (number + 1) * size)} of ${rows.length}`;
    pager.append(button("‹", number - 1, number === 0), status, button("›", number + 1, number === pages - 1));
  }

  // Opens or closes a line of a pivot, showing the lines under it that are open.
  function toggle(line) {
    const open = line.getAttribute("aria-expanded") !== "true";
    line.setAttribute("aria-expanded", String(open));
    const body = line.parentElement;
    const path = line.dataset.path;
    const under = (row, prefix) => row.dataset.path.startsWith(prefix.slice(0, -1) + ",");
    for (const row of body.querySelectorAll("tr[data-path]")) {
      if (!under(row, path)) continue;
      if (!open) {
        row.classList.add("hidden");
        continue;
      }
      // A line shows if each line above it, up to this one, is open.
      let shown = true;
      let parent = row.dataset.parent;
      while (parent && parent !== path) {
        const above = body.querySelector(`tr[data-path="${CSS.escape(parent)}"]`);
        if (above?.getAttribute("aria-expanded") !== "true") shown = false;
        parent = above?.dataset.parent;
      }
      row.classList.toggle("hidden", !shown);
    }
  }

  // ---- The drawer ----

  async function drawer(title, url) {
    const dialog = document.querySelector("#drawer");
    if (!dialog) return;
    dialog.querySelector("h2").textContent = title;
    const body = dialog.querySelector(".body");
    body.innerHTML = '<p class="note">Loading…</p>';
    if (!dialog.open) dialog.showModal();
    const response = await fetch(url);
    body.innerHTML = await response.text();
    drawAll(body);
  }

  // ---- Controls ----

  // Writes the values of the sliders and the summaries of the lists under `root`.
  function ready(root) {
    for (const output of root.querySelectorAll(".slider, .range")) show(output);
    for (const multi of root.querySelectorAll("details.multi")) summarize(multi);
  }

  // Writes the value of a slider, or the two of a range, beside it.
  function show(element) {
    const inputs = [...element.querySelectorAll("input[type=range]")];
    const output = element.querySelector("output");
    if (!output) return;
    if (!element.classList.contains("range")) output.textContent = inputs[0].value;
    else output.textContent = element.hasAttribute("data-unset") ? "Any" : `${inputs[0].value} – ${inputs[1].value}`;
  }

  function summarize(multi) {
    const checked = [...multi.querySelectorAll("input[type=checkbox]:checked")];
    const summary = multi.querySelector("summary");
    if (!summary) return;
    summary.textContent = checked.length === 0 ? "All" : checked.length === 1 ? checked[0].closest("label").textContent.trim() : `${checked.length} chosen`;
  }

  // Adds a tag of `value` to a tags block, if it has none of it.
  function tag(block, value) {
    value = value.trim();
    if (!value) return;
    const name = block.dataset.name;
    if ([...block.querySelectorAll("input[type=hidden]")].some((input) => input.value === value)) return;
    const element = document.createElement("span");
    element.className = "tag";
    const input = Object.assign(document.createElement("input"), { type: "hidden", name, value });
    const remove = Object.assign(document.createElement("button"), { type: "button", textContent: "×" });
    remove.setAttribute("aria-label", "Remove");
    element.append(input, document.createTextNode(value), remove);
    block.querySelector("input.entry").before(element);
    block.dispatchEvent(new Event("change", { bubbles: true }));
  }

  // Fills a block's options from its data-source, for the text typed in `input`.
  const suggest = settle(async (input) => {
    const source = input.dataset.source;
    if (!source) return;
    const params = query({ q: input.value });
    const response = await fetch(`${source}?${params}`);
    if (!response.ok) return;
    const options = await response.json();
    const multi = input.closest("details.multi");
    if (multi) {
      const list = multi.querySelector(".list");
      const name = multi.dataset.name;
      for (const label of [...list.children]) if (!label.querySelector("input:checked")) label.remove();
      for (const [value, text] of options) {
        if (list.querySelector(`input[value="${CSS.escape(value)}"]`)) continue;
        const label = document.createElement("label");
        const box = Object.assign(document.createElement("input"), { type: "checkbox", name, value });
        const span = Object.assign(document.createElement("span"), { textContent: text });
        label.append(box, span);
        list.append(label);
      }
      return;
    }
    const list = document.getElementById(input.getAttribute("list"));
    if (list) list.replaceChildren(...options.map(([value, text]) => Object.assign(document.createElement("option"), { value, textContent: text })));
  }, 250);

  const changed = settle(() => {
    const element = form();
    if (element?.dataset.apply === "button") {
      element.classList.add("dirty");
      return;
    }
    submit();
  }, 30);

  const typed = settle(() => changed(), 350);

  document.addEventListener("change", (event) => {
    const control = event.target.closest?.("form.controls");
    if (!control) return;
    if (event.target.matches("input.filter, input.entry")) return;
    const tree = event.target.closest("details.tree");
    if (tree && event.target.type === "checkbox") {
      for (const box of event.target.closest("li")?.querySelectorAll("input[type=checkbox]") ?? []) box.checked = event.target.checked;
    }
    const multi = event.target.closest("details.multi");
    if (multi) summarize(multi);
    changed();
  });

  document.addEventListener("input", (event) => {
    const target = event.target;
    if (!target.closest?.("form.controls")) return;
    if (target.matches("input[type=range]")) {
      const block = target.closest(".slider, .range");
      if (block?.classList.contains("range")) {
        block.removeAttribute("data-unset");
        const [low, high] = block.querySelectorAll("input[type=range]");
        for (const input of [low, high]) input.disabled = false;
        if (Number(low.value) > Number(high.value)) [low.value, high.value] = [high.value, low.value];
      }
      if (block) show(block);
      return;
    }
    if (target.matches("input.filter")) {
      const text = target.value.toLowerCase();
      for (const label of target.closest("details").querySelectorAll(".list label")) {
        label.hidden = !label.textContent.toLowerCase().includes(text);
      }
      suggest(target);
      return;
    }
    if (target.matches("input.entry")) return suggest(target);
    if (target.matches("[data-live]")) typed();
  });

  document.addEventListener("keydown", (event) => {
    const entry = event.target.closest?.("input.entry");
    if (entry && (event.key === "Enter" || event.key === ",")) {
      event.preventDefault();
      tag(entry.closest(".tags"), entry.value);
      entry.value = "";
    }
    if (event.target.matches?.("input.filter") && event.key === "Enter") event.preventDefault();
  });

  document.addEventListener("submit", (event) => {
    if (!event.target.matches("form.controls")) return;
    event.preventDefault();
    event.target.classList.remove("dirty");
    submit();
  });

  document.addEventListener("click", (event) => {
    const target = event.target;
    const heading = target.closest("table.grid th");
    if (heading) return sort(heading);
    const toggler = target.closest("table.pivot button.toggle");
    if (toggler) return toggle(toggler.closest("tr"));
    const set = target.closest("button.set");
    if (set) return send({ event: "set", target: set.dataset.target, state: set.dataset.state });
    if (target.closest("form.controls button.reset")) {
      return load(new URLSearchParams());
    }
    const check = target.closest("[data-check]");
    if (check) {
      const multi = check.closest("details.multi");
      for (const box of multi.querySelectorAll(".list label:not([hidden]) input[type=checkbox]")) {
        box.checked = check.dataset.check === "all" ? true : check.dataset.check === "none" ? false : !box.checked;
      }
      summarize(multi);
      return changed();
    }
    const remove = target.closest(".tags .tag button");
    if (remove) {
      const block = remove.closest(".tags");
      remove.closest(".tag").remove();
      return block.dispatchEvent(new Event("change", { bubbles: true }));
    }
    const rows = target.closest("[data-rows]");
    if (rows) {
      rows.closest("details")?.removeAttribute("open");
      return drawer(rows.dataset.title, rows.dataset.rows);
    }
    if (target.closest("#drawer button.close")) return document.querySelector("#drawer").close();
    const line = target.closest("table.grid tbody tr");
    if (line && !target.closest("a")) {
      if (line.dataset.link) return void (location.href = line.dataset.link);
      const detail = line.closest("table").dataset.detail;
      if (detail && line.dataset.row) {
        return drawer(line.cells[0]?.textContent.trim() || "Rows", `${detail}${detail.includes("?") ? "&" : "?"}_row=${encodeURIComponent(line.dataset.row)}`);
      }
    }
    // A click outside an open menu or multi closes it.
    for (const open of document.querySelectorAll("details.menu[open], details.multi[open]")) {
      if (!open.contains(target)) open.removeAttribute("open");
    }
  });

  // ---- Refreshing ----

  let timer = null;
  function refresh() {
    clearInterval(timer);
    const every = Number(views()?.dataset.refresh);
    if (!every) return;
    timer = setInterval(() => {
      if (document.visibilityState === "visible" && !running) load(query(), { push: false });
    }, every);
  }

  addEventListener("popstate", () => load(new URLSearchParams(location.search), { push: false }));

  document.addEventListener("DOMContentLoaded", () => {
    drawAll(document);
    ready(document);
    refresh();
    if ("dev" in document.body.dataset) {
      new EventSource("/_dev").addEventListener("change", () => location.reload());
    }
  });
})();
