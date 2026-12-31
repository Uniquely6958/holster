(() => {
  const form = document.querySelector("#add-link-form");
  if (!(form instanceof HTMLFormElement)) return;

  const tagInput = form.querySelector("#tag-input");
  const parentInput = form.querySelector("#tag-parent-input");
  const parentField = form.querySelector("#tag-parent-field");
  const datalist = form.querySelector("#available-tags");
  const addButton = form.querySelector("#add-tag");
  const selectedTags = form.querySelector("#selected-tags");
  const status = form.querySelector("#tag-picker-status");
  if (
    !(tagInput instanceof HTMLInputElement) ||
    !(parentInput instanceof HTMLInputElement) ||
    !(parentField instanceof HTMLElement) ||
    !(datalist instanceof HTMLDataListElement) ||
    !(addButton instanceof HTMLButtonElement) ||
    !(selectedTags instanceof HTMLElement) ||
    !(status instanceof HTMLElement)
  ) {
    return;
  }

  const options = [...datalist.options];
  const selected = new Set();

  function optionFor(value) {
    return options.find((option) => option.value === value);
  }

  function updateParentField() {
    const hasNewInput = tagInput.value.trim() && !optionFor(tagInput.value.trim());
    const hasSelectedNewTag = selectedTags.querySelector('input[name="new_tag"]');
    parentField.hidden = !hasNewInput && !hasSelectedNewTag;

    const parentId = optionFor(parentInput.value.trim())?.dataset.tagId || "";
    selectedTags.querySelectorAll('input[name="new_tag_parent"]').forEach((input) => {
      input.value = parentId;
    });
  }

  function addTag() {
    const name = tagInput.value.trim();
    if (!name) return true;

    const existing = optionFor(name);
    const parent = parentInput.value.trim() ? optionFor(parentInput.value.trim()) : undefined;
    if (!existing && parentInput.value.trim() && !parent) {
      status.textContent = "Choose a parent tag from the suggestions, or clear the parent field.";
      parentInput.focus();
      return false;
    }

    const tagId = existing?.dataset.tagId;
    const parentId = parent?.dataset.tagId || "";
    const key = tagId ? `id:${tagId}` : `new:${parentId}:${name.toLocaleLowerCase()}`;
    if (selected.has(key)) {
      tagInput.value = "";
      status.textContent = "That tag is already selected.";
      return true;
    }
    selected.add(key);

    const chip = document.createElement("span");
    chip.className = "tag-chip";
    const label = document.createElement("span");
    label.textContent = name;
    const remove = document.createElement("button");
    remove.type = "button";
    remove.className = "tag-remove";
    remove.textContent = "Remove";
    remove.setAttribute("aria-label", `Remove tag ${name}`);
    remove.addEventListener("click", () => {
      selected.delete(key);
      chip.remove();
      updateParentField();
    });
    chip.append(label, remove);

    const tagField = document.createElement("input");
    tagField.type = "hidden";
    if (tagId) {
      tagField.name = "tag_id";
      tagField.value = tagId;
      chip.dataset.tagId = tagId;
    } else {
      tagField.name = "new_tag";
      tagField.value = name;
      const parentField = document.createElement("input");
      parentField.type = "hidden";
      parentField.name = "new_tag_parent";
      parentField.value = parentId;
      chip.append(parentField);
    }
    chip.append(tagField);
    selectedTags.append(chip);
    tagInput.value = "";
    status.textContent = "";
    updateParentField();
    tagInput.focus();
    return true;
  }

  addButton.addEventListener("click", addTag);
  tagInput.addEventListener("input", updateParentField);
  parentInput.addEventListener("input", updateParentField);
  tagInput.addEventListener("keydown", (event) => {
    if (event.key === "Enter") {
      event.preventDefault();
      addTag();
    }
  });
  parentInput.addEventListener("keydown", (event) => {
    if (event.key === "Enter") event.preventDefault();
  });
  form.addEventListener("submit", (event) => {
    if (tagInput.value.trim() && !addTag()) event.preventDefault();
  });
  updateParentField();
})();
