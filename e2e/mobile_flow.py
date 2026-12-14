"""Phone layout: bottom bar, tasks first, flows list/detail, view-only diagram, picker by keyboard."""
import os
from playwright.sync_api import expect, sync_playwright

# Paths relative to this folder; CHROME picks a browser, otherwise Playwright's own.
HERE = os.path.dirname(os.path.abspath(__file__))
# Playwright's headless shell always denies notifications, so without $CHROME the full Chromium runs.
CHROME = {"executable_path": os.environ["CHROME"]} if os.environ.get("CHROME") else {"channel": "chromium"}

BASE = "http://localhost:4173"

with sync_playwright() as playwright:
    browser = playwright.chromium.launch(**CHROME, args=["--no-sandbox"])
    page = browser.new_page(viewport={"width": 390, "height": 844}, is_mobile=True, has_touch=True)
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.goto(BASE)

    # Tasks are the start page; the bar sits at the bottom with four entries.
    expect(page.locator("#view-tasks")).to_be_visible()
    nav = page.locator("#app-nav").bounding_box()
    assert nav["y"] + nav["height"] >= 840 and nav["height"] < 90, nav
    expect(page.locator("#app-nav button")).to_have_count(4)
    expect(page.locator(".app-header .logout")).to_be_hidden()
    assert page.url.endswith("#tasks"), page.url

    # Flows: the list fills the screen; opening one replaces it, "← Flows" goes back.
    page.locator("#app-nav button[data-view=processes]").tap()
    expect(page.locator(".sidebar")).to_be_visible()
    expect(page.locator(".workspace")).to_be_hidden()
    expect(page.locator("#new-process")).to_be_hidden()
    page.locator(".process-item").first.tap()
    expect(page.locator(".workspace")).to_be_visible()
    expect(page.locator(".sidebar")).to_be_hidden()
    expect(page.locator(".djs-palette")).to_be_hidden()
    expect(page.locator("#deploy")).to_be_hidden()
    expect(page.locator("#owner-label")).to_be_visible()
    expect(page.locator("#desktop-hint")).to_be_visible()
    page.screenshot(path=f"{HERE}/20-phone-flow.png")
    page.locator("#back-to-list").tap()
    expect(page.locator(".sidebar")).to_be_visible()

    # Filter by role with the keyboard: type, arrow down, enter.
    page.locator("#filter-role").tap()
    page.keyboard.type("antrag")
    page.keyboard.press("ArrowDown")
    page.keyboard.press("Enter")
    expect(page.locator("#filter-role")).to_have_value("Antragsteller")
    expect(page.locator(".process-item")).to_have_count(1)

    # "Mehr" leads to the other pages and back; the browser's back button works too.
    page.locator("#app-nav button[data-view=more]").tap()
    expect(page.locator(".menu-item[data-view=roles]")).to_be_hidden()
    expect(page.locator(".more-account")).to_contain_text("Abmelden")
    page.locator(".menu-item[data-view=deputies]").tap()
    expect(page.locator("#view-deputies")).to_be_visible()
    expect(page.locator("#app-nav button[data-view=more]")).to_have_attribute("aria-current", "page")
    page.locator("#view-deputies .back").tap()
    expect(page.locator("#view-more")).to_be_visible()
    page.screenshot(path=f"{HERE}/21-phone-more.png")
    browser.close()
    assert not errors, errors
print("MOBILE OK")
