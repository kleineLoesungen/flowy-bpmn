"""#153 Only documented: the owner switches a flow to documentation only;
it stays in the list, marked, but offers no start, the link to its start
form only says why, the engine refuses a start through the API, and its
BPMN says so as the standard isExecutable="false"."""
import json
import os
import urllib.error
import urllib.request

from playwright.sync_api import expect, sync_playwright

HERE = os.path.dirname(os.path.abspath(__file__))
CHROME = {"executable_path": os.environ["CHROME"]} if os.environ.get("CHROME") else {"channel": "chromium"}
BASE = "http://localhost:4173"
STORE = "http://localhost:8080"
ENGINE = "http://localhost:8082"
DEV = {"x-user-id": "dev", "x-user-admin": "true", "x-user-roles": "everyone,antragsteller"}


def call(url, method="GET", body=None, content_type="application/json"):
    data = body if isinstance(body, bytes) or body is None else json.dumps(body).encode()
    request = urllib.request.Request(url, data=data, method=method, headers={**DEV, "content-type": content_type})
    try:
        with urllib.request.urlopen(request) as response:
            return response.status, response.read()
    except urllib.error.HTTPError as error:
        return error.code, error.read()


def deployed_flow():
    call(f"{STORE}/elements", "POST", {"key": "antrag-stellen", "name": "Antrag stellen"})
    status, body = call(f"{STORE}/processes", "POST", {"name": "Urlaubsantrag", "ownerRole": "antragsteller"})
    assert status == 201, (status, body)
    process = json.loads(body)["id"]
    xml = open(f"{HERE}/leave.bpmn", "rb").read()
    status, body = call(f"{STORE}/processes/{process}/draft", "PUT", xml, "application/xml")
    assert status in (200, 204), (status, body)
    status, body = call(f"{STORE}/processes/{process}/versions", "POST")
    assert status == 201, (status, body)
    return process


def main():
    process = deployed_flow()
    errors = []
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(**CHROME)
        page = browser.new_page(viewport={"width": 1440, "height": 900})
        page.on("pageerror", lambda error: errors.append(str(error)))
        page.goto(f"{BASE}/#processes?id={process}")
        expect(page.locator("#start-instance")).to_be_visible()

        page.click("#flow-settings-toggle")
        page.check("#documentation-only")
        expect(page.locator("#notice")).to_have_text("„Urlaubsantrag“ ist jetzt nur dokumentiert.")
        expect(page.locator("#start-instance")).to_be_hidden()
        expect(page.locator("#documentation-badge")).to_be_visible()
        expect(page.locator(".process-item", has_text="Urlaubsantrag")).to_contain_text("Nur Doku")
        page.screenshot(path=f"{HERE}/153-documentation-only.png")

        # Its drafts say so in the standard, and nobody starts it.
        status, draft = call(f"{STORE}/processes/{process}/draft")
        assert b'isExecutable="false"' in draft, draft
        status, body = call(f"{ENGINE}/instances", "POST", {"processId": process})
        assert status == 409 and json.loads(body)["error"] == "documentation_only", (status, body)
        page.goto(f"{BASE}/?flow={process}&start=1")
        expect(page.locator("#notice")).to_have_text("Dieser Flow ist nur dokumentiert; Vorgänge daraus startet niemand.")
        expect(page.locator("#start-form")).to_be_hidden()

        # Started again, as before.
        page.click("#flow-settings-toggle")
        page.uncheck("#documentation-only")
        expect(page.locator("#notice")).to_have_text("Aus „Urlaubsantrag“ lassen sich wieder Vorgänge starten.")
        expect(page.locator("#start-instance")).to_be_visible()
        # The engine no longer refuses it for that (this run has no supervisor set, which it needs).
        status, body = call(f"{ENGINE}/instances", "POST", {"processId": process})
        assert json.loads(body)["error"] != "documentation_only", (status, body)
        browser.close()
    assert not errors, errors
    print("documentation flow ok")


if __name__ == "__main__":
    main()
