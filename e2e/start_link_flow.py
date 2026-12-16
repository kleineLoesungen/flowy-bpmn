"""#143 Start link: a link from outside (the Notion export) opens the flow's
start form for those who may start it; others see the start greyed and,
on opening the link or clicking it, which role they lack."""
import json
import os
import subprocess
import urllib.error
import urllib.request

from playwright.sync_api import expect, sync_playwright

HERE = os.path.dirname(os.path.abspath(__file__))
CHROME = {"executable_path": os.environ["CHROME"]} if os.environ.get("CHROME") else {"channel": "chromium"}
BASE = "http://localhost:4173"
STORE = "http://localhost:8080"
DEV = {"x-user-id": "dev", "x-user-admin": "true", "x-user-roles": "everyone,antragsteller"}
LACKING = "Du darfst diesen Flow nicht starten: Dir fehlt die Rolle „Antragsteller“."


def call(url, method="GET", body=None, content_type="application/json"):
    data = body if isinstance(body, bytes) or body is None else json.dumps(body).encode()
    request = urllib.request.Request(url, data=data, method=method, headers={**DEV, "content-type": content_type})
    try:
        with urllib.request.urlopen(request) as response:
            return response.status, response.read()
    except urllib.error.HTTPError as error:
        return error.code, error.read()


def deployed_flow():
    """The leave flow, started in the lane of the role "antragsteller"."""
    call(f"{STORE}/elements", "POST", {"key": "antrag-stellen", "name": "Antrag stellen"})
    status, body = call(f"{STORE}/processes", "POST", {"name": "Urlaubsantrag", "ownerRole": "antragsteller"})
    assert status == 201, (status, body)
    process = json.loads(body)["id"]
    xml = open(f"{HERE}/leave.bpmn", "rb").read()
    status, body = call(f"{STORE}/processes/{process}/draft", "PUT", xml, "application/xml")
    assert status in (200, 204), (status, body)
    status, body = call(f"{STORE}/processes/{process}/versions", "POST")
    assert status == 201, (status, body)
    status, body = call(f"{STORE}/processes/{process}")
    assert json.loads(body)["startRole"] == "antragsteller", body
    return process


def may_start(page, process):
    """Opens the link as a member of the start role: the start form is there at once."""
    page.goto(f"{BASE}/?flow={process}&start=1")
    expect(page.locator("#start-form")).to_be_visible()
    expect(page.locator("#start-name")).to_be_focused()
    # The query became the view; a reload shows the flow without the form.
    assert page.url == f"{BASE}/#processes?id={process}", page.url
    assert page.locator("#start-instance").get_attribute("aria-disabled") == "false"
    page.screenshot(path=f"{HERE}/150-start-link.png")
    page.click("#start-cancel")
    expect(page.locator("#start-instance")).to_be_visible()
    page.reload()
    expect(page.locator("#start-instance")).to_be_visible()
    expect(page.locator("#start-form")).to_be_hidden()


def may_not_start(page, process):
    """Opens the link without the role: a hint instead of the form, and the start greyed."""
    page.goto(f"{BASE}/?flow={process}&start=1")
    notice = page.locator("#notice")
    expect(notice).to_contain_text(LACKING)
    expect(page.locator("#start-form")).to_be_hidden()
    button = page.locator("#start-instance")
    expect(button).to_be_visible()
    expect(button).to_have_attribute("aria-disabled", "true")
    expect(button).to_have_attribute("title", "Starten dürfen nur Mitglieder der Rolle „Antragsteller“.")
    page.screenshot(path=f"{HERE}/151-start-link-lacking.png")
    page.evaluate("document.getElementById('notice').hidden = true")
    # Greyed, yet reachable: Playwright treats aria-disabled as not clickable, the browser
    # does not, so the keyboard stands in for the click.
    button.focus()
    page.keyboard.press("Enter")
    expect(notice).to_be_visible()
    expect(notice).to_contain_text(LACKING)
    expect(page.locator("#start-form")).to_be_hidden()


def main():
    process = deployed_flow()
    with sync_playwright() as p:
        browser = p.chromium.launch(**CHROME)
        subprocess.run([f"{HERE}/preview.sh", "dev", "false", "everyone,antragsteller"], check=True)
        dev = browser.new_page(viewport={"width": 1280, "height": 800})
        may_start(dev, process)
        dev.close()
        subprocess.run([f"{HERE}/preview.sh", "bob", "false", "everyone"], check=True)
        bob = browser.new_page(viewport={"width": 390, "height": 844})
        may_not_start(bob, process)
        # A link naming no flow opens flowy as usual.
        bob.goto(f"{BASE}/?flow=nicht-da&start=1")
        expect(bob.locator("#view-tasks")).to_be_visible()
        browser.close()
    print("START LINK OK")


main()
