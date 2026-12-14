"""End-to-end check of the roles page (admin) against Store and directory."""
import os
import urllib.request

from playwright.sync_api import expect, sync_playwright

# Paths relative to this folder; CHROME picks a browser, otherwise Playwright's own.
HERE = os.path.dirname(os.path.abspath(__file__))
# Playwright's headless shell always denies notifications, so without $CHROME the full Chromium runs.
CHROME = {"executable_path": os.environ["CHROME"]} if os.environ.get("CHROME") else {"channel": "chromium"}

def pick(page, selector, label):
    """Chooses `label` in a search picker: type it, then click the exact entry."""
    page.click(selector)
    page.fill(selector, label)
    listbox = page.locator(selector).get_attribute("aria-controls")
    page.locator(f"#{listbox} [role=option]").filter(has=page.get_by_text(label, exact=True)).first.click()


def go(page, view):
    """Opens a view from the bottom bar, or from "Mehr"."""
    if view in ("elements", "deputies", "roles"):
        page.click('#app-nav button[data-view="more"]')
        page.click(f'.menu-item[data-view="{view}"]')
    else:
        page.click(f'#app-nav button[data-view="{view}"]')


BASE = "http://localhost:4173"
OUT = HERE


def enrich_headers(user):
    request = urllib.request.Request("http://localhost:8081/internal/enrich", headers={"x-user-id": user})
    with urllib.request.urlopen(request) as response:
        return response.headers["x-user-roles"]


with sync_playwright() as playwright:
    browser = playwright.chromium.launch(**CHROME, args=["--no-sandbox"])
    page = browser.new_page(viewport={"width": 1300, "height": 800})
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.goto(BASE + "/#processes")

    # Admin sees the navigation and opens the roles page.
    expect(page.locator("#app-nav")).to_be_visible()
    go(page, "roles")
    expect(page.locator("#view-roles")).to_be_visible()
    expect(page.locator("#view-processes")).to_be_hidden()
    expect(page.locator(".role-item")).to_have_count(1)  # only "Jeder"
    expect(page.locator(".role-item").first).to_contain_text("Jeder")

    # The key follows the name, umlauts included.
    page.fill("#new-role-name", "Teamleitung Süd")
    expect(page.locator("#new-role-key")).to_have_value("teamleitung-sued")
    page.click("#new-role-form button[type=submit]")
    expect(page.locator("#roles-notice")).to_have_text("Rolle „Teamleitung Süd“ angelegt.")
    page.fill("#new-role-name", "Antragsteller")
    page.click("#new-role-form button[type=submit]")
    expect(page.locator(".role-item")).to_have_count(3)

    # A taken key is rejected with a German message.
    page.fill("#new-role-name", "Antragsteller")
    page.click("#new-role-form button[type=submit]")
    expect(page.locator("#roles-notice")).to_have_text("Eine Rolle mit dieser Kennung gibt es schon.")

    # Assign Bob to "Teamleitung Süd"; the gateway then gets the role.
    page.fill("#user-search", "bob")
    page.locator(".user-item", has_text="Bob").click()
    pick(page, "#user-add-role", "Teamleitung Süd")
    expect(page.locator("#user-roles")).to_contain_text("Teamleitung Süd")
    expect(page.locator(".role-item", has_text="teamleitung-sued")).to_contain_text("1 Mitglied")
    assert enrich_headers("bob") == "everyone,teamleitung-sued", enrich_headers("bob")

    # Rename keeps the key.
    name = page.locator(".role-item", has_text="teamleitung-sued").locator("input")
    name.fill("Teamleitung")
    name.press("Enter")
    expect(page.locator("#roles-notice")).to_have_text("Rolle heißt jetzt „Teamleitung“.")
    expect(page.locator(".user-item", has_text="Bob")).to_contain_text("Teamleitung")
    page.screenshot(path=f"{OUT}/7-roles.png")

    # Unassign again.
    page.get_by_role("button", name="Rolle Teamleitung entfernen").click()
    expect(page.locator("#user-roles")).to_have_text("noch keine Rolle")
    expect(page.locator(".role-item", has_text="teamleitung-sued")).to_contain_text("0 Mitglieder")
    assert enrich_headers("bob") == "everyone"

    # Back to processes: creating a process still works.
    go(page, "processes")
    page.click("#new-process")
    page.fill("#new-process-name", "Urlaubsantrag")
    # Without an own role there is nothing to preselect.
    page.click("#new-process-form button[type=submit]")
    expect(page.locator("#notice")).to_contain_text("welcher Rolle der Prozess gehört")
    pick(page, "#new-process-owner", "Antragsteller")
    page.click("#new-process-form button[type=submit]")
    expect(page.locator("#process-name")).to_have_text("Urlaubsantrag")

    browser.close()
    assert not errors, errors
print("ROLES E2E OK")
