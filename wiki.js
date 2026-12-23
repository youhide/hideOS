// The wiki works without this: it folds the list of pages on a phone, and
// copies commands.
const pages = document.querySelector(".pages");
const narrow = matchMedia("(max-width: 900px)");
const fold = () => (pages.open = !narrow.matches);
narrow.addEventListener("change", fold);
fold();

document.querySelectorAll(".prose pre").forEach((pre) => {
  const block = document.createElement("div");
  block.className = "block";
  pre.replaceWith(block);
  const copy = document.createElement("button");
  copy.type = "button";
  copy.textContent = "Copy";
  copy.addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText(pre.innerText.trimEnd());
      copy.textContent = "Copied";
    } catch {
      copy.textContent = "Failed";
    }
    setTimeout(() => (copy.textContent = "Copy"), 2000);
  });
  // A long line scrolls, also by keyboard.
  pre.tabIndex = 0;
  block.append(pre, copy);
});
