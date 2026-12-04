/** All user-facing texts of the editor (German, the language of the app). */
export const messages = {
  appName: 'flowy',
  processes: 'Prozesse',
  newProcess: 'Neu',
  newProcessName: 'Name des Prozesses',
  create: 'Anlegen',
  cancel: 'Abbrechen',
  noProcesses: 'Noch keine Prozesse.',
  pickProcess: 'Wähle links einen Prozess.',
  draft: 'Entwurf',
  version: (number: number) => `Version ${number}`,
  noVersion: 'noch nicht deployt',
  latestVersion: (number: number) => `aktuell: Version ${number}`,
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
    process_count: 'Das Diagramm muss genau einen Prozess enthalten.',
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
    unnamed_lane:
      'Eine Lane mit Aufgaben braucht einen Namen – er ist die Gruppe, die die Aufgaben erledigen darf.',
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
  } as Record<string, string | undefined>,
  unknownError: 'Das hat nicht geklappt. Bitte versuche es noch einmal.',
} as const;

export type StaticMessage = {
  [Key in keyof typeof messages]: (typeof messages)[Key] extends string ? Key : never;
}[keyof typeof messages];
