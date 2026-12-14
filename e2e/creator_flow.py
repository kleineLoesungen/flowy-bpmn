"""A task of "everyone" comes back to whoever started; nobody else sees it."""
import os
import subprocess

from playwright.sync_api import expect, sync_playwright

# Paths relative to this folder; CHROME picks a browser, otherwise Playwright's own.
HERE = os.path.dirname(os.path.abspath(__file__))
# Playwright's headless shell always denies notifications, so without $CHROME the full Chromium runs.
CHROME = {"executable_path": os.environ["CHROME"]} if os.environ.get("CHROME") else {"channel": "chromium"}

BASE = "http://localhost:4173"
with sync_playwright() as playwright:
    browser = playwright.chromium.launch(**CHROME, args=["--no-sandbox"])
    errors = []
    subprocess.run([f"{HERE}/preview.sh", "bob", "false", "everyone"], check=True)
    page = browser.new_page(viewport={"width": 390, "height": 844}, is_mobile=True)
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.goto(BASE)
    card = page.locator(".task-card", has_text="Nachbessern")
    expect(card).to_contain_text("Für dich – du hast den Vorgang gestartet")
    page.screenshot(path=f"{HERE}/25-creator.png")
    page.close()
    for other in ["dora", "dev"]:
        subprocess.run([f"{HERE}/preview.sh", other, "false", "everyone"], check=True)
        page = browser.new_page()
        page.goto(BASE)
        expect(page.locator("#task-list")).to_be_visible()
        expect(page.locator(".task-card", has_text="Nachbessern")).to_have_count(0)
        page.close()
    # The lane picker explains "everyone".
    subprocess.run([f"{HERE}/preview.sh", "dev", "true", "everyone,antragsteller"], check=True)
    page = browser.new_page(viewport={"width": 1300, "height": 800})
    page.goto(BASE + "/#processes")
    page.click("#new-process")
    page.fill("#new-process-name", "Jeder-Test")
    page.click("#new-process-form button[type=submit]")
    lane = page.locator('#modeler [data-element-id="Lane_1"]')
    expect(lane).to_be_visible()
    box = lane.bounding_box()
    page.mouse.click(box["x"] + 15, box["y"] + box["height"] / 2)
    page.click("#lane-role")
    page.fill("#lane-role", "jeder")
    expect(page.locator(".picker-option").first).to_contain_text("Jeder (startet; danach der Ersteller)")
    browser.close()
    assert not errors, errors
print("CREATOR OK")
