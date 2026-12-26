export const privacyAvvRules = [
  {
    id: "ast_subprocessor_without_consent",
    title: "Unterauftragsverarbeitung ohne Genehmigungsvorbehalt",
    knowledgeBaseId: "dsgvo_28_3",
    severity: "hoch",
    match({ paragraph }) {
      if (!/(?:Unterauftrag|Subunternehmer|Sub-?Processor)/i.test(paragraph.text)) return null;
      if (!/(?:ohne\s+(?:vorherige\s+)?(?:Zustimmung|Genehmigung)|bedarf\s+keiner|frei\s+w(?:ä|ae)hlbar)/i.test(paragraph.text)) return null;
      return {
        excerpt: paragraph.text.slice(0, 400),
        why: "Der Auftragsverarbeiter darf Unterauftragnehmer ohne Genehmigung einsetzen; Art. 28 Abs. 2 DSGVO verlangt eine Genehmigung.",
        suggestion: "Vorherige schriftliche Genehmigung oder allgemeine Genehmigung mit Liste, Vorabinformation und Widerspruchsrecht vereinbaren.",
      };
    },
  },
  {
    id: "ast_audit_right_excluded",
    title: "Ausschluss von Auditrechten bei Auftragsverarbeitung",
    knowledgeBaseId: "dsgvo_28_3",
    severity: "hoch",
    match({ paragraph }) {
      if (!/(?:Audit|Pr(?:ü|ue)fungsrecht|Kontrollrecht)/i.test(paragraph.text)) return null;
      if (!/(?:ausgeschlossen|nicht\s+berechtigt|kein\s+(?:Audit|Pr(?:ü|ue)fungsrecht))/i.test(paragraph.text)) return null;
      return {
        excerpt: paragraph.text.slice(0, 400),
        why: "Prüfungsrechte des Verantwortlichen werden ausgeschlossen; Art. 28 Abs. 3 lit. h DSGVO setzt sie voraus.",
        suggestion: "Prüfungsrecht nach Ankündigung oder Vorlage eines aktuellen unabhängigen Prüfungsberichts (ISO 27001 / SOC 2) vorsehen.",
      };
    },
  },
];
