"""Comment, "Demnächst", the Vorgänge list with filters and paging, and flow → Vorgänge."""
import os
import json
import subprocess
import urllib.request

from playwright.sync_api import expect, sync_playwright

# Paths relative to this folder; CHROME picks a browser, otherwise Playwright's own.
HERE = os.path.dirname(os.path.abspath(__file__))
# Playwright's headless shell always denies notifications, so without $CHROME the full Chromium runs.
CHROME = {"executable_path": os.environ["CHROME"]} if os.environ.get("CHROME") else {"channel": "chromium"}

BASE = "http://localhost:4173"
ENGINE = "http://localhost:8082"
DEV = {"x-user-id": "dev", "x-user-name": "Dev", "x-user-roles": "everyone,antragsteller"}


def preview(user, admin, roles):
    subprocess.run([f"{HERE}/preview.sh", user, admin, roles], check=True)


def engine(method, path, body=None, headers=DEV):
    request = urllib.request.Request(
        f"{ENGINE}{path}", method=method, data=json.dumps(body).encode() if body is not None else None,
        headers={**headers, "content-type": "application/json"},
    )
    with urllib.request.urlopen(request) as response:
        return json.load(response)


def pick(page, selector, label):
    page.click(selector)
    page.fill(selector, label)
    listbox = page.locator(selector).get_attribute("aria-controls")
    page.locator(f"#{listbox} [role=option]").filter(has=page.get_by_text(label, exact=True)).first.click()


process_id = json.loads(open("/tmp/process_id").read())
for _ in range(3):
    engine("POST", "/instances", {"processId": process_id})

with sync_playwright() as playwright:
    browser = playwright.chromium.launch(**CHROME, args=["--no-sandbox"])
    errors = []

    def open_page(user, roles):
        preview(user, "false", roles)
        page = browser.new_page(viewport={"width": 1300, "height": 900})
        page.on("pageerror", lambda error: errors.append(str(error)))
        page.goto(BASE)
        return page

    # Boss: nothing to do yet, but three approvals coming for sure.
    page = open_page("boss", "everyone")
    expect(page.locator("#task-list")).to_have_text("Keine offenen Aufgaben.")
    # Per instance: the approval, and the two calendar tasks behind its decision.
    expect(page.locator("#upcoming-list .upcoming-item")).to_have_count(9)
    coming = page.locator("#upcoming-list .upcoming-item", has_text="Review request")
    expect(coming).to_have_count(3)
    expect(coming.first).to_contain_text("Review request")
    expect(coming.first).to_contain_text("Für dich als Vorgesetzten · kommt sicher")
    expect(coming.first).to_contain_text("Gerade offen: Antrag stellen")
    page.close()

    # Dev completes one request with a comment.
    page = open_page("dev", "everyone,antragsteller")
    expect(page.locator(".task-card")).to_have_count(3)
    card = page.locator(".task-card").first
    card.get_by_label("Kommentar zu Antrag stellen").fill("Bitte bis Freitag")
    card.get_by_role("button", name="Erledigt").click()
    expect(page.locator("#tasks-notice")).to_have_text("„Antrag stellen“ ist erledigt.")
    expect(page.locator(".task-card")).to_have_count(2)
    page.close()

    # Boss: one approval now; the calendar tasks only if approved.
    page = open_page("boss", "everyone")
    expect(page.locator(".task-card")).to_have_count(1)
    conditional = page.locator(".upcoming-item", has_text="Enter in team calendar").first
    expect(conditional).to_contain_text("nur falls „Approved?“: yes")
    page.screenshot(path=f"{HERE}/22-upcoming.png", full_page=True)
    page.close()

    # Many more instances, to page through.
    for _ in range(50):
        engine("POST", "/instances", {"processId": process_id})
    page = open_page("dev", "everyone,antragsteller")
    page.click('#app-nav button[data-view="instances"]')
    # One instance from the engine test is completed already.
    expect(page.locator("#instance-summary")).to_have_text("54 Vorgänge")
    expect(page.locator(".instance-item")).to_have_count(50)
    page.click("#instance-more")
    expect(page.locator(".instance-item")).to_have_count(54)
    expect(page.locator("#instance-more")).to_be_hidden()
    page.select_option("#instance-status", "completed")
    expect(page.locator("#instance-summary")).to_have_text("1 Vorgang")
    expect(page.locator(".instance-item .badge")).to_have_text("abgeschlossen")
    page.select_option("#instance-status", "all")
    page.fill("#instance-search", "gibt es nicht")
    expect(page.locator("#instance-summary")).to_have_text("0 Vorgänge")
    page.fill("#instance-search", "urlaub")
    expect(page.locator("#instance-summary")).to_have_text("54 Vorgänge")
    pick(page, "#instance-flow", "Urlaubsantrag")
    expect(page.locator('#instance-scope input[value="visible"]')).to_be_checked()
    expect(page.locator("#instance-version")).to_be_visible()
    expect(page.locator("#instance-version option").nth(1)).to_have_text("Version 1 · 53 laufend · 1 abgeschlossen")
    page.screenshot(path=f"{HERE}/23-instances.png")

    # From the flow to its instances.
    page.click('#app-nav button[data-view="processes"]')
    page.locator(".process-item", has_text="Urlaubsantrag").click()
    page.click("#process-instances")
    expect(page.locator("#view-instances")).to_be_visible()
    expect(page.locator("#instance-flow")).to_have_value("Urlaubsantrag")
    assert "process=" in page.url, page.url
    expect(page.locator("#instance-summary")).to_have_text("54 Vorgänge")
    browser.close()
    assert not errors, errors

# The comment is in the history.
mine = engine("GET", "/instances?status=running&limit=100")
commented = [i for i in mine["items"] if i["tasks"] and i["tasks"][0]["name"] == "Review request"]
detail = engine("GET", f"/instances/{commented[0]['id']}")
assert detail["tasks"][0]["comment"] == "Bitte bis Freitag", detail["tasks"][0]
print("OVERVIEW OK")
