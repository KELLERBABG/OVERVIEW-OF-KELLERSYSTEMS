export const paymentRules = [
  {
    id: "ast_payment_term_excessive",
    title: "Überlange Zahlungsfrist",
    knowledgeBaseId: "bgb_271a",
    severity: "mittel",
    match({ paragraph }) {
      const match = paragraph.text.match(/\b(?:innerhalb\s+von\s+)?(\d{2,3})\s*Tagen?\b[^.]{0,60}\b(?:zahlbar|f(?:ä|ae)llig|Rechnung)\b/i);
      if (!match) return null;
      const days = Number(match[1]);
      if (days <= 60) return null;
      return {
        excerpt: paragraph.text.slice(0, 400),
        why: `Die Zahlungsfrist von ${days} Tagen liegt oberhalb der Playbook-Grenze von 60 Tagen.`,
        suggestion: "Zahlungsfrist auf 30 bis maximal 45 Tage nach Rechnungszugang verkürzen; gesetzliche Verzugszinsen ausdrücklich vorbehalten.",
      };
    },
  },
  {
    id: "ast_default_interest_excluded",
    title: "Ausschluss gesetzlicher Verzugszinsen",
    knowledgeBaseId: "bgb_288",
    severity: "hoch",
    match({ paragraph }) {
      if (!/(?:Verzugszins|Verzugszinsen)/i.test(paragraph.text)) return null;
      if (!/(?:ausgeschlossen|entf(?:ä|ae)llt|nicht\s+geschuldet)/i.test(paragraph.text)) return null;
      return {
        excerpt: paragraph.text.slice(0, 400),
        why: "Gesetzliche Verzugszinsen werden ausgeschlossen; das benachteiligt den Gläubiger unangemessen.",
        suggestion: "Verzugszinsen nach § 288 Abs. 2 BGB (9 Prozentpunkte über dem Basiszinssatz) vereinbaren.",
      };
    },
  },
];
