// Shows this installation's address in the examples instead of a placeholder.
for (const element of document.querySelectorAll('[data-address]')) {
  element.textContent = window.location.origin;
}
