"""#151 Working hours: an admin sets when a working day starts and ends, sees
how long it is, and finds it kept after a reload."""
import os

from playwright.sync_api import expect, sync_playwright

HERE = os.path.dirname(os.path.abspath(__file__))
CHROME = {"executable_path": os.environ["CHROME"]} if os.environ.get("CHROME") else {"channel": "chromium"}
BASE = "http://localhost:4173"


def main():
    errors = []
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(**CHROME)
        page = browser.new_page(viewport={"width": 1280, "height": 900})
        page.on("pageerror", lambda error: errors.append(str(error)))
        page.goto(BASE + "/#more")
        page.get_by_role("button", name="Arbeitszeit").click()
        expect(page.locator("#working-hours-start")).to_have_value("08:00")
        expect(page.locator("#working-hours-end")).to_have_value("16:00")

        # Less than an hour is refused with the server's reason.
        page.fill("#working-hours-end", "08:30")
        page.click("#working-hours-form button[type=submit]")
        expect(page.locator("#working-hours-notice")).to_be_visible()
        expect(page.locator("#working-hours-notice")).to_have_attribute("data-kind", "error")

        page.fill("#working-hours-start", "07:30")
        page.fill("#working-hours-end", "16:00")
        page.click("#working-hours-form button[type=submit]")
        expect(page.locator("#working-hours-notice")).to_have_text(
            "Arbeitszeit 07:30–16:00 gespeichert; ein Arbeitstag hat 8,5 Stunden."
        )
        page.screenshot(path=f"{HERE}/96-working-hours.png")
        page.reload()
        expect(page.locator("#working-hours-start")).to_have_value("07:30")
        expect(page.locator("#working-hours-end")).to_have_value("16:00")
        browser.close()
    assert not errors, errors
    print("working hours flow ok")


if __name__ == "__main__":
    main()
