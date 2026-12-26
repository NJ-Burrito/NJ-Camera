const $ = s => document.querySelector(s), all = s => document.querySelectorAll(s), cam = $("#cam"), bell = $("#bell"), still = matchMedia("(prefers-reduced-motion: reduce)").matches;
// Each piece is a picture of the whole scene with only that piece on it, so it always lands in its place.
const drop = el => { if (!still) el.animate([{ translate: "0 -5%", opacity: 0 }, { translate: "0 0", opacity: 1 }], { duration: 320, easing: "cubic-bezier(.2,1.5,.5,1)" }); };
all("[data-put]").forEach(b => b.addEventListener("click", async () => {
  const on = b.ariaPressed !== "true", el = cam.querySelector(`[data-${b.dataset.put}]`);
  all(`[data-put=${b.dataset.put}]`).forEach(o => (o.ariaPressed = "false")); b.ariaPressed = String(on); el.classList.add("off");
  if (!on) return;
  el.src = `scene/${b.dataset.src}.webp`; try { await el.decode(); } catch { return; }
  if (b.ariaPressed === "true") { el.classList.remove("off"); drop(el); }
}));
// It looks at the mouse. Its face is at 72% of the picture's width and 63% of its height.
if (!still) addEventListener("pointermove", e => { const r = cam.getBoundingClientRect(), k = r.width / 1672, d = (at, half) => Math.max(-1, Math.min(1, at / half)); cam.style.setProperty("--x", d(e.clientX - r.left - r.width * .72, 520 * k) * 11 * k + "px"); cam.style.setProperty("--y", d(e.clientY - r.top - r.height * .63, 400 * k) * 9 * k + "px"); }, { passive: true });
bell.addEventListener("click", () => { const on = bell.ariaPressed !== "true"; bell.ariaPressed = String(on); document.body.classList.toggle("hidden-now", on); bell.lastChild.textContent = on ? "Show me again" : "Ring the bell"; });
// On a phone the app is wider than the page: it opens on the face.
const view = $(".screen"), middle = () => (view.scrollLeft = (view.scrollWidth - view.clientWidth) / 2); $("#shot").addEventListener("load", middle); middle();
all("[data-shot]").forEach(b => b.addEventListener("click", () => { all("[data-shot]").forEach(o => (o.ariaPressed = String(o === b))); $("#shot").src = `shots/${b.dataset.shot}.webp`; $("#shot").alt = b.dataset.alt; }));
