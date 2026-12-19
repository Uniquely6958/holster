(() => {
  const form = document.querySelector("#add-link-form");
  if (!(form instanceof HTMLFormElement)) return;

  const urlInput = form.querySelector("#link-url");
  const titleInput = form.querySelector("#link-title");
  const status = form.querySelector("#title-lookup-status");
  const submitButton = form.querySelector("button[type=submit]");
  if (
    !(urlInput instanceof HTMLInputElement) ||
    !(titleInput instanceof HTMLInputElement) ||
    !(status instanceof HTMLElement) ||
    !(submitButton instanceof HTMLButtonElement)
  ) {
    return;
  }

  const maxBytes = 64 * 1024;
  let lookupInProgress = false;
  let submittingAfterLookup = false;

  async function retrieveTitle(url) {
    const controller = new AbortController();
    const timeout = setTimeout(() => controller.abort(), 5000);
    try {
      const response = await fetch(url, {
        mode: "cors",
        credentials: "omit",
        referrerPolicy: "no-referrer",
        signal: controller.signal,
      });
      if (!response.ok) throw new Error("Page request failed.");
      if (!(response.headers.get("content-type") || "").toLowerCase().includes("text/html")) {
        throw new Error("The URL did not return an HTML page.");
      }

      const reader = response.body?.getReader();
      if (!reader) throw new Error("The page response could not be read.");
      const decoder = new TextDecoder();
      let html = "";
      let bytesRead = 0;
      try {
        while (bytesRead < maxBytes) {
          const part = await reader.read();
          if (part.done) {
            html += decoder.decode();
            break;
          }
          const chunk = part.value.subarray(0, maxBytes - bytesRead);
          bytesRead += chunk.byteLength;
          html += decoder.decode(chunk, { stream: true });
          if (/<\/title\s*>/i.test(html)) break;
        }
      } finally {
        await reader.cancel().catch(() => {});
      }

      const title = new DOMParser()
        .parseFromString(html, "text/html")
        .querySelector("title")
        ?.textContent?.trim();
      if (!title) throw new Error("No page title was found near the start of the page.");
      return title;
    } finally {
      clearTimeout(timeout);
    }
  }

  form.addEventListener("submit", async (event) => {
    if (submittingAfterLookup || titleInput.value.trim()) {
      submittingAfterLookup = false;
      return;
    }
    event.preventDefault();
    if (lookupInProgress) return;

    lookupInProgress = true;
    submitButton.disabled = true;
    status.textContent = "Trying to retrieve the page title...";
    try {
      const title = await retrieveTitle(urlInput.value.trim());
      if (!titleInput.value.trim()) titleInput.value = title;
      status.textContent = "Page title retrieved.";
    } catch {
      status.textContent =
        "Could not retrieve the title. The site may block browser access; saving with the URL as the title.";
    } finally {
      lookupInProgress = false;
      submitButton.disabled = false;
      submittingAfterLookup = true;
      if (event.submitter instanceof HTMLButtonElement) {
        form.requestSubmit(event.submitter);
      } else {
        form.requestSubmit();
      }
    }
  });
})();
