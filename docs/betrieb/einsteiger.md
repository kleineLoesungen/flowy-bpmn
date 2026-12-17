# Einrichten für Einsteiger

Der einfachste Weg, flowy produktiv zu betreiben: mit dem mitgelieferten Login Pocket ID und der mitgelieferten Datenbank auf einem eigenen Server mit öffentlichen Namen. Am Ende meldest du dich mit einem Passkey an und bist Admin.

Nur ausprobieren, etwa auf dem eigenen Rechner? Dafür steht im [README](../../README.md#local-test-without-a-domain) der Abschnitt „Local test without a domain“. Diese Anleitung funktioniert dort nicht, weil Let's Encrypt für Namen ohne öffentlichen Server keine Zertifikate ausstellt.

## Was du brauchst

- Einen Linux-Server mit Internetzugang, erreichbar über die Ports **80 und 443** (TCP, für HTTP/3 auch 443 UDP).
- **Docker** mit Compose ab Version 2.20, [installiert nach der Anleitung von Docker](https://docs.docker.com/engine/install/), dazu `git` und `openssl`.
- **Zwei Namen in deiner Domain**, die auf den Server zeigen (A- bzw. AAAA-Eintrag), zum Beispiel `flowy.example.com` für flowy und `id.example.com` für den Login. Die Zertifikate holt flowy selbst bei Let's Encrypt.

Der erste Start übersetzt die Dienste von flowy; auf einem kleinen Server kann das eine halbe Stunde dauern.

## Schritt für Schritt

### 1. flowy holen

```bash
git clone https://github.com/kleineLoesungen/flowy-bpmn.git flowy
cd flowy
```

### 2. Einstellungen anlegen

Mit deinen beiden Namen:

```bash
ops/init-env.sh flowy.example.com id.example.com
```

Das legt die Datei `.env` an, mit zufälligen Geheimnissen, dem mitgelieferten Login und der mitgelieferten Datenbank. Bewahre eine Kopie der `.env` sicher auf, etwa in einem Passwort-Manager: ohne sie nützt auch eine Sicherung nichts.

### 3. Starten

```bash
docker compose up -d --build
```

### 4. Den Login einrichten

1. Öffne `https://id.example.com`. Solange Pocket ID noch kein Konto hat, zeigt es **Set up Pocket ID**; lege dort dein Konto mit einem Passkey an. Du bist damit Admin von Pocket ID.
2. Unter **User Groups** eine Gruppe mit dem Namen `flowy-admins` anlegen und dich hinzufügen. Wer in dieser Gruppe ist, ist Admin in flowy.
3. Unter **Clients** einen Client anlegen:
   - Name: `flowy`
   - Callback URL: `https://flowy.example.com/oauth2/callback`

   Nach dem Speichern zeigt Pocket ID **Client ID** und **Client Secret**.
4. Den Client freigeben: Einen neuen Client darf in Pocket ID zunächst **niemand** nutzen, auch du nicht. Öffne beim Client den Bereich **Allowed User Groups** und wähle eine der beiden Möglichkeiten:
   - **Unrestrict**: Alle, die ein Konto in Pocket ID haben, dürfen sich bei flowy anmelden. Das passt, wenn Pocket ID nur für flowy da ist.
   - Nur ausgewählte Gruppen: Lege unter **User Groups** eine Gruppe `flowy` an, nimm alle auf, die flowy nutzen sollen, und wähle beim Client `flowy` und `flowy-admins` aus.

### 5. Den Login mit flowy verbinden

Trage die beiden Werte in die `.env` ein, etwa mit `nano .env`:

```
OIDC_CLIENT_ID=<Client ID aus Pocket ID>
OIDC_CLIENT_SECRET=<Client Secret aus Pocket ID>
```

Dann übernehmen:

```bash
docker compose up -d
```

### 6. Prüfen

```bash
ops/check.sh
```

Steht am Ende „Alles in Ordnung“, öffne `https://flowy.example.com` und melde dich mit deinem Passkey an. Ein Hinweis „noch keine Sicherung“ ist am ersten Tag normal.

Bricht die Anmeldung in Pocket ID ab, weil du keinen Zugriff auf den Client hast, fehlt die Freigabe aus Schritt 4.4.

## Die ersten Schritte in flowy

1. Unter **Mehr → Rollen** die Rollen deines Teams anlegen, zum Beispiel „Antragsteller“ oder „Personal“.
2. Weitere Personen in Pocket ID unter **Users** anlegen und ihnen einen Anmelde-Link schicken. Hast du den Client nur für die Gruppe `flowy` freigegeben, nimm sie dort auf, sonst kommen sie nicht hinein. Sobald sie sich einmal bei flowy angemeldet haben, gibst du ihnen unter **Rollen** ihre Rollen und legst Vorgesetzte fest.
3. Unter **Mehr → Arbeitszeit** festlegen, wann ein Arbeitstag beginnt und endet (Vorgabe 8–16 Uhr). Damit rechnet flowy Bearbeitungszeiten in Stunden in Arbeitstage um und misst, wie lange Vorgänge wirklich dauern.
4. Unter **Flows** den ersten Ablauf modellieren, prüfen und veröffentlichen; danach kann ihn jeder mit dem Recht dazu starten.

## Später zuschalten

- **Mail und Web Push** für Benachrichtigungen: siehe [Fortgeschritten](fortgeschritten.md#benachrichtigungen).
- Die **Sicherung** läuft schon jede Nacht: siehe [Sicherung](sicherung.md).
