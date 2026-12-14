"""Tiny SMTP receiver for tests: writes every mail to /tmp/mails/<n>.eml."""
import os, socketserver
os.makedirs("/tmp/mails", exist_ok=True)

class Handler(socketserver.StreamRequestHandler):
    def reply(self, line):
        self.wfile.write((line + "\r\n").encode())
    def handle(self):
        self.reply("220 sink ESMTP")
        data, in_data = [], False
        for raw in self.rfile:
            line = raw.decode(errors="replace").rstrip("\r\n")
            if in_data:
                if line == ".":
                    os.makedirs("/tmp/mails", exist_ok=True)
                    n = len(os.listdir("/tmp/mails"))
                    open(f"/tmp/mails/{n}.eml", "w").write("\n".join(data))
                    data, in_data = [], False
                    self.reply("250 queued")
                else:
                    data.append(line[1:] if line.startswith("..") else line)
                continue
            verb = line[:4].upper()
            if verb in ("EHLO", "HELO"):
                self.reply("250 sink")
            elif verb == "DATA":
                in_data = True
                self.reply("354 go ahead")
            elif verb == "QUIT":
                self.reply("221 bye")
                return
            else:
                self.reply("250 ok")

socketserver.ThreadingTCPServer.allow_reuse_address = True
socketserver.ThreadingTCPServer(("127.0.0.1", 2525), Handler).serve_forever()
