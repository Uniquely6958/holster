(() => {
  const sidebar = document.querySelector(".sidebar");
  if (!(sidebar instanceof HTMLDetailsElement)) return;

  document.addEventListener("click", (event) => {
    if (sidebar.open && event.target instanceof Node && !sidebar.contains(event.target)) {
      sidebar.open = false;
    }
  });
})();
