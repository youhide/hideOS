// hideOS's website: a little motion, and the stars. The page is whole without it.
document.documentElement.classList.add("js");

const nav = document.querySelector(".nav");
const onScroll = () => nav.classList.toggle("scrolled", scrollY > 12);
addEventListener("scroll", onScroll, { passive: true });
onScroll();

// Fade sections in as they arrive.
const observer = new IntersectionObserver(
  (entries) => entries.forEach((e) => e.isIntersecting && (e.target.classList.add("in"), observer.unobserve(e.target))),
  { rootMargin: "0px 0px -8% 0px" },
);
document.querySelectorAll(".reveal").forEach((el) => observer.observe(el));

// The hero's screen straightens up as you scroll to it.
const tilt = document.querySelector("[data-tilt] .window");
if (tilt && !matchMedia("(prefers-reduced-motion: reduce)").matches) {
  const update = () => {
    const t = Math.min(1, scrollY / 420);
    tilt.style.transform = `rotateX(${14 * (1 - t)}deg) scale(${0.96 + 0.04 * t})`;
  };
  addEventListener("scroll", update, { passive: true });
  update();
}

// A light that follows the pointer over the feature cards.
document.querySelectorAll(".card").forEach((card) =>
  card.addEventListener("pointermove", (e) => {
    const r = card.getBoundingClientRect();
    card.style.setProperty("--mx", `${e.clientX - r.left}px`);
    card.style.setProperty("--my", `${e.clientY - r.top}px`);
  }),
);

// How many stars, when GitHub answers.
fetch("https://api.github.com/repos/youhide/hideOS")
  .then((r) => (r.ok ? r.json() : Promise.reject()))
  .then((repo) => {
    if (!repo.stargazers_count) return;
    const el = document.querySelector("[data-stars]");
    el.textContent = `★ ${repo.stargazers_count.toLocaleString()}`;
    el.hidden = false;
  })
  .catch(() => {});
