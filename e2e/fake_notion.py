"""Stand-in for the Notion API, for the browser flows (ADR 25).

Answers what the exporter asks of Notion and keeps what it got, as Notion
would: one database with its columns and views, pages with properties,
Markdown, images and files. GET /_state
shows it all to a flow, POST /_reset forgets it. Port from the first argument.
"""
import json, re, sys, threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

LOCK = threading.Lock()
STATE = {}


def reset():
    STATE.clear()
    STATE.update(databases={}, pages={}, views={}, uploads=0, files={}, requests=0)


def columns_of(source):
    """The database whose data source this is."""
    return next((db for db in STATE["databases"].values() if db["source"] == source), None)


reset()


class Handler(BaseHTTPRequestHandler):
    def answer(self, status, body):
        data = json.dumps(body).encode()
        self.send_response(status)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def body(self):
        raw = self.rfile.read(int(self.headers.get("content-length", 0)))
        self.raw = raw
        try:
            return json.loads(raw)
        except ValueError:
            return {}

    def authorized(self):
        if self.path.startswith("/_") or self.path == "/health":
            return True
        if not self.headers.get("authorization", "").startswith("Bearer ") or not self.headers.get("notion-version"):
            self.answer(401, {"object": "error", "code": "unauthorized", "message": "API token is invalid."})
            return False
        return True

    def do_GET(self):
        if not self.authorized():
            return
        with LOCK:
            if self.path == "/_state":
                return self.answer(200, STATE)
            if self.path == "/health":
                return self.answer(200, {"status": "ok"})
            path = self.path.split("?")[0]
            match = re.fullmatch(r"/v1/data_sources/([^/]+)", path)
            if match and columns_of(match[1]) is not None:
                columns = columns_of(match[1])["columns"]
                return self.answer(200, {"id": match[1], "properties": {name: {"id": f"id-{name}", "name": name} for name in columns}})
            if path == "/v1/views":
                return self.answer(200, {"results": [{"object": "view", "id": id_} for id_ in STATE["views"]], "has_more": False})
            match = re.fullmatch(r"/v1/views/([^/]+)", path)
            if match and match[1] in STATE["views"]:
                return self.answer(200, {"object": "view", "id": match[1], "name": STATE["views"][match[1]]["name"]})
            match = re.fullmatch(r"/v1/blocks/([^/]+)/children", path)
            if match and match[1] in STATE["pages"]:
                page = STATE["pages"][match[1]]
                headings = [line[3:] for line in page.get("markdown", "").splitlines() if line.startswith("## ")]
                return self.answer(200, {"results": [
                    {"id": f"{match[1]}-h{n}", "type": "heading_2", "heading_2": {"rich_text": [{"plain_text": text}]}}
                    for n, text in enumerate(headings)
                ]})
        self.answer(404, {"object": "error", "code": "object_not_found", "message": "Not found."})

    def do_POST(self):
        if not self.authorized():
            return
        body = self.body()
        with LOCK:
            STATE["requests"] += 1
            if self.path == "/_reset":
                reset()
                return self.answer(200, {})
            if self.path == "/v1/databases":
                number = len(STATE["databases"]) + 1
                STATE["databases"][f"db-{number}"] = {
                    "parent": body.get("parent"), "description": body.get("description"),
                    "title": "".join(part["text"]["content"] for part in body.get("title", [])),
                    "source": f"ds-{number}",
                    "columns": list(body.get("initial_data_source", {}).get("properties", {})),
                }
                # Notion makes a database with one table view.
                STATE["views"][f"view-{len(STATE['views']) + 1}"] = {"name": "Default view", "database": f"db-{number}"}
                return self.answer(200, {"id": f"db-{number}", "data_sources": [{"id": f"ds-{number}"}]})
            if self.path == "/v1/pages":
                page = f"page-{len(STATE['pages']) + 1}"
                STATE["pages"][page] = {"properties": body.get("properties", {}), "in_trash": False, "images": 0, "files": []}
                return self.answer(200, {"id": page})
            if self.path == "/v1/views":
                view = f"view-{len(STATE['views']) + 1}"
                created = {
                    "name": body.get("name"), "database": body.get("database_id"),
                    "position": body.get("position", {}).get("type"), "configuration": body.get("configuration"),
                }
                # Tabs in order: "start" goes in front.
                views = list(STATE["views"].items())
                views.insert(0 if created["position"] == "start" else len(views), (view, created))
                STATE["views"] = dict(views)
                return self.answer(200, {"object": "view", "id": view})
            if self.path == "/v1/file_uploads":
                STATE["uploads"] += 1
                upload = f"upload-{STATE['uploads']}"
                STATE["files"][upload] = {"filename": body.get("filename"), "content_type": body.get("content_type")}
                return self.answer(200, {"id": upload})
            match = re.fullmatch(r"/v1/file_uploads/([^/]+)/send", self.path)
            if match:
                # Multipart: kept as text, enough to see what was sent.
                STATE["files"].get(match[1], {})["content"] = self.raw.decode("utf-8", "replace")
                return self.answer(200, {"status": "uploaded"})
        self.answer(404, {"object": "error", "code": "object_not_found", "message": "Not found."})

    def do_PATCH(self):
        if not self.authorized():
            return
        body = self.body()
        with LOCK:
            STATE["requests"] += 1
            path = self.path.split("?")[0]
            match = re.fullmatch(r"/v1/views/([^/]+)", path)
            if match and match[1] in STATE["views"]:
                STATE["views"][match[1]].update(name=body.get("name"), configuration=body.get("configuration"))
                return self.answer(200, {"object": "view", "id": match[1]})
            match = re.fullmatch(r"/v1/(databases|data_sources|pages|blocks)/([^/]+)(/markdown|/children)?", path)
            if match:
                kind, id_, rest = match.groups()
                if kind == "data_sources":
                    STATE.setdefault("columns_added", []).extend(body.get("properties", {}).keys())
                    database = columns_of(id_)
                    for name, column in body.get("properties", {}).items():
                        if database is None:
                            break
                        if "name" in column and name in database["columns"]:
                            database["columns"][database["columns"].index(name)] = column["name"]
                        elif name not in database["columns"]:
                            database["columns"].append(name)
                    return self.answer(200, {"id": id_})
                if kind == "databases" and id_ in STATE["databases"]:
                    STATE["databases"][id_]["description"] = body.get("description")
                    if "title" in body:
                        STATE["databases"][id_]["title"] = "".join(part["text"]["content"] for part in body["title"])
                    return self.answer(200, {"id": id_})
                page = STATE["pages"].get(id_)
                if page is not None and kind == "pages" and rest == "/markdown":
                    page["markdown"] = body.get("replace_content", {}).get("new_str", "")
                    page["images"] = 0
                    page["files"] = []
                    return self.answer(200, {"object": "page_markdown"})
                if page is not None and kind == "pages":
                    page["properties"].update(body.get("properties", {}))
                    page["in_trash"] = body.get("in_trash", page["in_trash"])
                    return self.answer(200, {"id": id_})
                if page is not None and kind == "blocks" and rest == "/children":
                    page["images"] += sum(1 for child in body.get("children", []) if child.get("type") == "image")
                    page["files"] += [
                        STATE["files"].get(child["file"]["file_upload"]["id"], {})
                        for child in body.get("children", [])
                        if child.get("type") == "file"
                    ]
                    return self.answer(200, {"results": []})
        self.answer(404, {"object": "error", "code": "object_not_found", "message": "Not found."})

    def do_DELETE(self):
        if not self.authorized():
            return
        with LOCK:
            STATE["requests"] += 1
            match = re.fullmatch(r"/v1/views/([^/]+)", self.path.split("?")[0])
            if match and STATE["views"].pop(match[1], None) is not None:
                return self.answer(200, {"object": "view", "id": match[1]})
        self.answer(404, {"object": "error", "code": "object_not_found", "message": "Not found."})

    def log_message(self, format, *args):
        sys.stderr.write("notion: " + format % args + "\n")


ThreadingHTTPServer.allow_reuse_address = True
ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), Handler).serve_forever()
