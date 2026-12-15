# Sicherheits-Checkliste

flowy bringt sichere Vorgaben mit: nur Caddy ist von außen erreichbar, mit HTTPS, HSTS und Content-Security-Policy; die Dienste laufen ohne root, mit schreibgeschütztem Dateisystem, und prüfen bei jeder Anfrage die Rechte. Diese Liste deckt ab, was beim Betrieb dazukommt.

## Einmal bei der Einrichtung

- [ ] `.env` ist nur für dich lesbar (`chmod 600 .env`) und liegt nicht in Git; eine Kopie liegt in einem Passwort-Manager.
- [ ] Alle Geheimnisse sind zufällig erzeugt (`ops/init-env.sh` oder `openssl rand`), keins steht noch auf `change-me`. `ops/check.sh` meldet nichts mehr.
- [ ] Die Firewall des Servers lässt nur 80, 443 und deinen Zugang (z. B. SSH mit Schlüssel, ohne Passwort) durch.
- [ ] Die Gruppe `ADMIN_GROUP` hat nur die Personen, die wirklich Admin sein müssen.
- [ ] Mit Pocket ID: Dein Admin-Konto hat zwei Passkeys, etwa Handy und Rechner, damit du dich nicht aussperrst. Neue Personen legst du selbst an.
- [ ] Mail läuft nur verschlüsselt (`smtps://` oder `?tls=required`).
- [ ] Die Sicherungen werden auf einen anderen Rechner kopiert, und dort ist der Ordner so geschützt wie die Datenbank (siehe [Sicherung](sicherung.md)).

## Regelmäßig

- [ ] **Monatlich:** [Update](update.md) von flowy einspielen und das Betriebssystem des Servers aktualisieren.
- [ ] **Monatlich:** `ops/check.sh` laufen lassen.
- [ ] **Vierteljährlich:** eine Sicherung probehalber zurückspielen, am besten auf einem zweiten Server.
- [ ] **Vierteljährlich:** Admins und Rollen durchsehen; was niemand mehr braucht, entfernen.
- [ ] Verlässt jemand das Team: beim Login-Anbieter sperren, in flowy Rollen und Vertretungen anpassen und unter **Mehr → API-Schlüssel** mit „Schlüssel aller Personen zeigen“ seine Schlüssel widerrufen. Ein Schlüssel arbeitet sonst weiter, solange er gilt.
- [ ] **Vierteljährlich:** unter **Mehr → API-Schlüssel** alle Schlüssel durchsehen; was lange nicht benutzt wurde, widerrufen.

## Wenn etwas passiert ist

- **Ein Geheimnis ist bekannt geworden** (etwa die `.env` versehentlich geteilt): sofort neu erzeugen. Ein neues `COOKIE_SECRET` meldet alle ab; neues OIDC-Secret beim Anbieter erzeugen und eintragen; Passwörter von Datenbank und Mailserver ändern. Danach `docker compose up -d`.
- **Ein API-Schlüssel ist bekannt geworden:** unter **Mehr → API-Schlüssel** sofort widerrufen; er funktioniert dann nicht mehr. Ein Schlüssel kann keine neuen Schlüssel anlegen.
- **Daten sind verloren oder beschädigt:** eine Sicherung zurückspielen (`ops/restore.sh`); das Skript hält flowy dabei an.
