export const ipDataRules = [
  {
    id: "ast_data_ownership_vendor",
    title: "Eigentumszuweisung an Kundendaten",
    knowledgeBaseId: "dsgvo_28",
    severity: "hoch",
    match({ paragraph }) {
      const text = paragraph.text;
      if (!/\bDaten\b/i.test(text)) return null;
      if (!/\bEigentum\b/i.test(text)) return null;
      if (!/\b(?:Anbieter|Auftragnehmer|Lieferant|Vendor|Dienstleister)\b/i.test(text)) return null;
      if (/\b(?:Kunde|Auftraggeber)\b[^.]{0,40}\bEigentum\b/i.test(text) && !/\bAnbieter\b[^.]{0,20}\bEigentum\b/i.test(text)) return null;
      return {
        excerpt: paragraph.text.slice(0, 400),
        why: "Die Klausel weist dem Anbieter Eigentum an Daten zu. Bei personenbezogenen Daten fehlt dafür regelmäßig eine Rechtsgrundlage; wirtschaftlich entwertet sie die Portierbarkeit.",
        suggestion: "Klarstellen, dass der Kunde Inhaber aller Rechte an seinen Daten bleibt und der Anbieter nur ein beschränktes Nutzungsrecht zur Leistungserbringung erhält.",
      };
    },
  },
  {
    id: "ast_ip_assignment_overbroad",
    title: "Pauschale Rechteübertragung an Arbeitsergebnissen",
    knowledgeBaseId: "bgb_307",
    severity: "mittel",
    match({ paragraph }) {
      const text = paragraph.text;
      if (!/(?:s(?:ä|ae)mtliche|alle)\s+(?:Rechte|Nutzungsrechte)/i.test(text)) return null;
      if (!/(?:Arbeitsergebnis|Werk|Liefergegenstand|Software)/i.test(text)) return null;
      if (/\b(?:Verg(?:ü|ue)tung|Gegenleistung)\b/i.test(text)) return null;
      return {
        excerpt: paragraph.text.slice(0, 400),
        why: "Alle Rechte werden übertragen, ohne die Gegenleistung oder den Verwendungszweck zu benennen.",
        suggestion: "Rechteübertragung auf den vertraglich vereinbarten Verwendungszweck und die vereinbarte Vergütung begrenzen.",
      };
    },
  },
];
