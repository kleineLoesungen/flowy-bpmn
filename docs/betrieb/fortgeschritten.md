# Einrichten für Fortgeschrittene

flowy mit eigenem Login-Anbieter, eigener Datenbank, Mail und Web Push. Alle Einstellungen stehen in der `.env`; eine vollständige Liste mit Bedeutung steht im [README](../../README.md#configuration). Voraussetzungen wie bei den [Einsteigern](einsteiger.md#was-du-brauchst), aber nur ein Name in deiner Domain, wenn der Login-Anbieter schon läuft.

## 1. `.env` anlegen

```bash
cp .env.example .env
chmod 600 .env
```

Dann der Reihe nach füllen:

| Einstellung | Wert |
|---|---|
| `COMPOSE_PROFILES` | leer für externen Login und externe Datenbank; `pocket-id` und/oder `db` für die mitgelieferten |
| `DOMAIN` | Name von flowy, z. B. `flowy.example.com` |
| `COOKIE_SECRET` | `openssl rand -base64 32 \| tr -- '+/' '-_'` |
| `ADMIN_GROUP` | Gruppe der Admins, so wie der Login-Anbieter sie schickt (Vorgabe `flowy-admins`) |
| `TIME_ZONE` | Zeitzone für Fälligkeiten, Erinnerungen und die Arbeitszeit, Vorgabe `Europe/Berlin`. Die Arbeitszeit selbst legen Admins in flowy unter **Mehr → Arbeitszeit** fest. |

## 2. Login-Anbieter

flowy spricht OpenID Connect über oauth2-proxy. Lege beim Anbieter einen Client an:

- **Typ:** vertraulich (mit Secret), Ablauf „Authorization Code“
- **Redirect-/Callback-URL:** `https://<DOMAIN>/oauth2/callback`
- **Scopes:** `openid email profile groups` (`OIDC_SCOPE`)
- **Gruppen** im Claim `groups` des ID-Tokens: daraus kennt flowy die Admins. Rechte in flowy selbst vergeben Admins über Rollen; sonst braucht niemand eine Gruppe.

Lehnt der Anbieter den Scope `groups` ab, setze `OIDC_SCOPE=openid email profile` und sorge beim Anbieter dafür, dass der Claim `groups` trotzdem im Token steht.

In der `.env`:

```
OIDC_ISSUER_URL=https://login.example.com/realms/firma
OIDC_CLIENT_ID=flowy
OIDC_CLIENT_SECRET=...
```

Getestet ist flowy mit Pocket ID. Dort darf einen neuen Client zunächst niemand nutzen: unter **Allowed User Groups** mit **Unrestrict** für alle freigeben oder die Gruppen auswählen, die flowy nutzen. Hinweise zu anderen verbreiteten Anbietern:

- **Keycloak:** dem Client einen Mapper „Group Membership“ mit dem Claim `groups` geben und „Full group path“ ausschalten, damit der Gruppenname ohne `/` ankommt.
- **Microsoft Entra ID:** unter „Token configuration“ den Gruppen-Claim hinzufügen. Entra schickt die Objekt-IDs der Gruppen, also `ADMIN_GROUP` auf die Objekt-ID der Admin-Gruppe setzen.
- **Google** schickt keine Gruppen, dann gibt es keine Admins. Nimm stattdessen einen Anbieter mit Gruppen davor, etwa Pocket ID.

Ob die Gruppen ankommen, siehst du nach dem Anmelden: Admins sehen unter **Mehr** den Punkt **Rollen**.

Schickt der Anbieter nur bestätigte E-Mail-Adressen, kannst du `OIDC_ALLOW_UNVERIFIED_EMAIL=false` setzen; flowy vergibt nie Rechte nach E-Mail.

## 3. Datenbank

Ein eigenes PostgreSQL (flowy wird mit Version 19 getestet). Lege Benutzer und Datenbank an; jeder Dienst legt darin sein eigenes Schema an:

```sql
CREATE USER flowy WITH PASSWORD '...';
CREATE DATABASE flowy OWNER flowy;
```

In der `.env`, mit TLS zur Datenbank:

```
DATABASE_URL=postgres://flowy:...@db.example.com:5432/flowy?sslmode=require
```

Die nächtliche [Sicherung](sicherung.md) sichert auch eine externe Datenbank. Hast du eine eigene Sicherung der Datenbank, stelle `BACKUP_HOUR` trotzdem nicht ab: die Sicherung von flowy passt immer zur Version von flowy.

## 4. Benachrichtigungen

Beides ist freiwillig; ohne läuft flowy wie bisher, nur ohne Benachrichtigungen.

**Web Push** auf Handys und im Browser:

```bash
docker compose run --rm --no-deps notify generate-vapid-key
```

Den ausgegebenen Schlüssel als `NOTIFY_VAPID_PRIVATE_KEY` eintragen. Jede Person schaltet Push unter **Mehr → Benachrichtigungen** ein; auf dem iPhone muss flowy dafür auf dem Home-Bildschirm liegen.

**Mail** als Sammelmail:

```
SMTP_URL=smtps://benutzer:passwort@mail.example.com:465
MAIL_FROM=flowy <flowy@example.com>
MAIL_DIGEST_MINUTES=15
```

Mit STARTTLS auf Port 587: `smtp://benutzer:passwort@mail.example.com:587?tls=required`. Sonderzeichen im Passwort URL-kodieren (`@` als `%40`).

## 5. Starten und prüfen

```bash
docker compose up -d --build
ops/check.sh
```

Melde dich danach als Mitglied von `ADMIN_GROUP` an und lege unter **Mehr → Rollen** die Rollen an, wie bei den [Einsteigern](einsteiger.md#die-ersten-schritte-in-flowy).
