"""#36 + Hauptfarbe: notification settings, test message, choosing the main colour."""
import os
import subprocess

from playwright.sync_api import expect, sync_playwright

# Paths relative to this folder; CHROME picks a browser, otherwise Playwright's own.
HERE = os.path.dirname(os.path.abspath(__file__))
# Playwright's headless shell always denies notifications, so without $CHROME the full Chromium runs.
CHROME = {"executable_path": os.environ["CHROME"]} if os.environ.get("CHROME") else {"channel": "chromium"}

BASE = "http://localhost:4173"
DB = os.environ.get("DATABASE_URL", "postgres://flowy:flowy@localhost/flowy")


def queued(user):
    out = subprocess.run(["psql", "-qtA", DB, "-c", f"SELECT count(*) FROM notify.messages WHERE user_id = '{user}' AND title = 'Test von flowy'"],
                         capture_output=True, text=True, check=True)
    return int(out.stdout.strip())


subprocess.run([f"{HERE}/preview.sh", "erin", "false", "everyone"], check=True)
# Start from the defaults, also after an aborted run.
subprocess.run(["curl", "-s", "-o", "/dev/null", "-X", "PUT", "-H", "x-user-id: erin", "-H", "content-type: application/json",
                "-d", '{"push":true,"mail":"off"}', "http://localhost:8083/notify/settings"], check=True)
before = queued("erin")
with sync_playwright() as playwright:
    browser = playwright.chromium.launch(**CHROME, args=["--no-sandbox"])
    errors = []
    for scheme in ["light", "dark"]:
        # Playwright's Chromium blocks notifications unless the page may ask.
        page = browser.new_page(
            viewport={"width": 390, "height": 844}, is_mobile=True, color_scheme=scheme, permissions=["notifications"]
        )
        page.on("pageerror", lambda error: errors.append(str(error)))
        page.goto(BASE + "/#more")
        page.locator(".menu-item", has_text="Benachrichtigungen").click()
        expect(page.locator("#push-device-state")).to_contain_text("dieses Gerät")
        expect(page.locator("#push-device-toggle")).to_have_text("Auf diesem Gerät einschalten")
        expect(page.locator("#push-enabled")).to_be_checked()
        expect(page.locator("#mail-off")).to_be_checked()
        expect(page.locator("#mail-digest-label")).to_have_text("Gesammelt per Mail, höchstens jede Minute")
        expect(page.locator("#mail-hint")).to_have_text("Dein Login liefert keine Mail-Adresse.")
        expect(page.locator("#mail-digest")).to_be_disabled()
        page.screenshot(path=f"{HERE}/50-notifications-{scheme}.png", full_page=True)
        page.close()

    page = browser.new_page(permissions=["notifications"])
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.goto(BASE + "/#notifications")
    expect(page.locator("#push-device-state")).to_contain_text("dieses Gerät")
    page.uncheck("#push-enabled")
    expect(page.locator("#notifications-notice")).to_have_text("Gespeichert.")
    page.reload()
    expect(page.locator("#push-device-state")).to_contain_text("dieses Gerät")
    expect(page.locator("#push-enabled")).not_to_be_checked()
    page.check("#push-enabled")
    expect(page.locator("#notifications-notice")).to_have_text("Gespeichert.")
    page.click("#notify-test")
    expect(page.locator("#notifications-notice")).to_contain_text("Testnachricht ist unterwegs")
    assert queued("erin") == before + 1

    # Main colour: lila by default, kept in this browser.
    page.goto(BASE + "/#appearance")
    expect(page.locator(".swatch")).to_have_count(7)
    expect(page.locator(".swatch input[value=lila]")).to_be_checked()
    assert page.evaluate("document.documentElement.dataset.accent") is None
    page.locator(".swatch", has_text="Blau").click()
    assert page.evaluate("document.documentElement.dataset.accent") == "blau"
    page.reload()
    assert page.evaluate("document.documentElement.dataset.accent") == "blau"
    page.goto(BASE + "/#tasks")
    color = page.evaluate("getComputedStyle(document.documentElement).getPropertyValue('--accent').trim()")
    assert color == "#2563eb", color
    page.goto(BASE + "/#appearance")
    page.locator(".swatch", has_text="Lila").click()
    assert page.evaluate("document.documentElement.dataset.accent") is None
    page.close()

    for scheme, accent in [("light", "Petrol"), ("dark", "Orange")]:
        page = browser.new_page(viewport={"width": 1280, "height": 800}, color_scheme=scheme)
        page.goto(BASE + "/#appearance")
        page.locator(".swatch", has_text=accent).click()
        page.screenshot(path=f"{HERE}/51-appearance-{scheme}.png")
        page.goto(BASE + "/#tasks")
        page.wait_for_timeout(600)
        page.screenshot(path=f"{HERE}/52-tasks-{accent.lower()}-{scheme}.png")
        page.close()
    browser.close()
    assert not errors, errors
print("SETTINGS OK")
