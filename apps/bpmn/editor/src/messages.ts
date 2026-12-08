/** All user-facing texts of the editor (German, the language of the app). */
export const messages = {
  appName: 'flowy',
  processes: 'Prozesse',
  roles: 'Rollen',
  users: 'Nutzer',
  user: 'Nutzer',
  lastSeen: 'Zuletzt angemeldet',
  usersHint: 'Nutzer erscheinen hier nach ihrer ersten Anmeldung. Häkchen setzen oder entfernen speichert sofort.',
  noUsers: 'Noch niemand hat sich angemeldet.',
  roleName: 'Name der Rolle',
  roleKey: 'kennung',
  roleKeyHint:
    'Die Kennung wird aus dem Namen gebildet und lässt sich später nicht ändern – Prozesse verweisen darauf. Der Name lässt sich jederzeit ändern.',
  everyone: 'Jeder',
  everyoneHint: 'eingebaut – alle angemeldeten Nutzer',
  memberCount: (count: number) => (count === 1 ? '1 Mitglied' : `${count} Mitglieder`),
  roleCreated: (name: string) => `Rolle „${name}“ angelegt.`,
  roleRenamed: (name: string) => `Rolle heißt jetzt „${name}“.`,
  newProcess: 'Neu',
  newProcessName: 'Name des Prozesses',
  newProcessOwner: 'Gehört der Rolle',
  noRoleHint: 'Um Prozesse anzulegen, brauchst du eine Rolle. Ein Admin kann sie dir zuweisen.',
  ownedBy: (role: string) => `Rolle: ${role}`,
  noOwner: 'ohne Rolle (nur Admins)',
  ownerRole: 'Rolle',
  ownerChanged: (process: string, role: string) => `„${process}“ gehört jetzt der Rolle „${role}“.`,
  delete: 'Löschen',
  confirmDelete: (name: string) => `„${name}“ wurde nie deployt und wird endgültig gelöscht. Fortfahren?`,
  confirmArchive: (name: string) =>
    `„${name}“ hat deployte Versionen und wird archiviert: Er verschwindet aus der Liste, seine Versionen bleiben erhalten. Fortfahren?`,
  deleted: (name: string) => `„${name}“ wurde gelöscht.`,
  archived: (name: string) => `„${name}“ wurde archiviert.`,
  laneRole: 'Rolle dieser Lane',
  chooseRole: 'Rolle wählen …',
  unknownRoleOption: (key: string) => `${key} (gibt es nicht mehr)`,
  logout: 'Abmelden',
  create: 'Anlegen',
  cancel: 'Abbrechen',
  noProcesses: 'Noch keine Prozesse.',
  pickProcess: 'Wähle links einen Prozess.',
  draft: 'Entwurf',
  version: (number: number) => `Version ${number}`,
  check: 'Prüfen',
  save: 'Speichern',
  deploy: 'Deployen',
  readOnly: 'Nur ansehen – deployte Versionen lassen sich nicht ändern.',
  noVersionYet: 'Für diesen Prozess wurde noch keine Version deployt.',
  unsaved: 'Ungespeicherte Änderungen',
  savedAt: (time: string) => `Gespeichert ${time}`,
  checkPassed: 'Keine Probleme gefunden – der Prozess kann deployt werden.',
  deployed: (number: number) => `Version ${number} ist deployt.`,
  problemsTitle: (count: number) => (count === 1 ? '1 Problem' : `${count} Probleme`),
  discardChanges: 'Es gibt ungespeicherte Änderungen. Trotzdem verwerfen?',
  diagramLoadFailed: 'Das Diagramm konnte nicht geladen werden.',

  /** Texts for the problem codes of the Store's BPMN check. */
  problems: {
    invalid_xml: 'Die Datei ist kein gültiges XML.',
    not_bpmn: 'Die Datei ist kein BPMN-Diagramm.',
    process_count:
      'Das Diagramm muss genau einen Prozess enthalten. Für mehrere Beteiligte nutze Lanes in einem Pool statt mehrerer Pools.',
    unsupported_element:
      'Dieses Element wird nicht unterstützt. Erlaubt sind Start- und Endereignisse, Aufgaben, exklusive und parallele Gateways.',
    unsupported_event_definition:
      'Nur einfache Start- und Endereignisse sind erlaubt, keine Timer, Nachrichten o. Ä.',
    condition_not_supported:
      'Bedingungen an Pfeilen werden nicht unterstützt – am Gateway wählt der Nutzer den Weg.',
    missing_id: 'Ein Element hat keine ID.',
    duplicate_id: 'Diese ID kommt mehrfach vor.',
    start_event_count: 'Der Prozess braucht genau ein Startereignis.',
    end_event_missing: 'Der Prozess braucht mindestens ein Endereignis.',
    unknown_flow_reference: 'Dieser Pfeil verbindet kein gültiges Element.',
    invalid_flow_count:
      'Die Pfeile passen nicht: Aufgaben haben genau einen ausgehenden Pfeil, zum Verzweigen dient ein Gateway.',
    unnamed_choice:
      'Jeder Weg aus einem exklusiven Gateway braucht einen Namen – er ist die Auswahl für den Nutzer.',
    lane_without_role:
      'Diese Lane hat Aufgaben, aber keine Rolle. Wähle die Lane aus und setze oben ihre Rolle.',
    unknown_role: 'Diese Lane verweist auf eine Rolle, die es nicht (mehr) gibt.',
    unreachable: 'Dieses Element ist vom Start aus nicht erreichbar.',
    dead_end: 'Von diesem Element führt kein Weg zu einem Ende.',
  } as Record<string, string | undefined>,

  /** Texts for the error codes of the Store API. */
  errors: {
    network: 'Keine Verbindung zum Server.',
    forbidden: 'Dafür fehlen dir die Rechte.',
    process_not_found: 'Diesen Prozess gibt es nicht.',
    draft_missing: 'Es gibt noch keinen gespeicherten Entwurf.',
    draft_unchanged: 'Der Entwurf entspricht der neuesten Version – es gibt nichts zu deployen.',
    invalid_name: 'Der Name muss 1 bis 200 Zeichen haben.',
    empty_draft: 'Der Entwurf ist leer.',
    invalid_bpmn: 'Der Prozess hat Probleme und kann so nicht deployt werden.',
    role_exists: 'Eine Rolle mit dieser Kennung gibt es schon.',
    invalid_role_key:
      'Die Kennung darf nur Kleinbuchstaben, Ziffern und Bindestriche enthalten und muss mit einem Buchstaben oder einer Ziffer beginnen.',
    invalid_role_name: 'Der Name muss 1 bis 100 Zeichen haben.',
    built_in_role: '„Jeder“ ist eingebaut und lässt sich weder ändern noch zuweisen.',
    unknown_role: 'Mindestens eine dieser Rollen gibt es nicht mehr. Bitte neu laden.',
    user_not_found: 'Diesen Nutzer gibt es nicht.',
    role_not_found: 'Diese Rolle gibt es nicht.',
    no_role: 'Um Prozesse anzulegen, brauchst du eine Rolle. Ein Admin kann sie dir zuweisen.',
    invalid_owner_role: 'Ein Prozess muss einer Rolle gehören (nicht „Jeder“).',
    process_archived: 'Dieser Prozess ist archiviert und lässt sich nicht mehr ändern.',
    directory_unavailable: 'Die Rollen können gerade nicht geladen werden. Bitte später erneut versuchen.',
  } as Record<string, string | undefined>,
  unknownError: 'Das hat nicht geklappt. Bitte versuche es noch einmal.',
} as const;

export type StaticMessage = {
  [Key in keyof typeof messages]: (typeof messages)[Key] extends string ? Key : never;
}[keyof typeof messages];
