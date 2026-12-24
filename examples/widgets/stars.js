// <eagle-stars>: a rating of one to data-props.max stars, for
// ui.widget { name = "stars", values = s, props = { max = 5 } }. It keeps a hidden input
// of its param's name with the rating, and sends "change" when it is clicked.
customElements.define("eagle-stars", class extends HTMLElement {
  connectedCallback() {
    const { max = 5 } = JSON.parse(this.dataset.props || "{}");
    const [value = 0] = JSON.parse(this.dataset.values || "[]");
    const input = this.querySelector("input[type=hidden]") ?? Object.assign(document.createElement("input"), { type: "hidden", name: this.dataset.name });
    input.value = value || "";
    this.replaceChildren(input);
    for (let star = 1; star <= max; star++) {
      const button = Object.assign(document.createElement("button"), { type: "button", textContent: star <= value ? "★" : "☆" });
      button.style.cssText = "border:0;background:none;padding:0 .1rem;font-size:1.2rem;color:var(--accent);cursor:pointer";
      button.addEventListener("click", () => {
        input.value = String(input.value) === String(star) ? "" : String(star);
        [...this.querySelectorAll("button")].forEach((each, place) => (each.textContent = place < Number(input.value) ? "★" : "☆"));
        this.dispatchEvent(new Event("change", { bubbles: true }));
      });
      this.append(button);
    }
  }
});
