export const euDataActRules = [
  {
    id: "ast_data_act_egress_fee",
    title: "Wechselgebühr für Datenexport",
    knowledgeBaseId: "data_act_25",
    severity: "hoch",
    match({ paragraph }) {
      if (!/(?:Export|Daten(?:ü|ue)bertragung|Portierung|Wechsel)/i.test(paragraph.text)) return null;
      const fee = paragraph.text.match(/\b(?:Geb(?:ü|ue)hr|Entgelt|Kosten|Preis)\b[^.]{0,80}\b(?:Export|(?:ü|ue)bertragung|Portierung|Wechsel)\b/i);
      if (!fee) return null;
      if (/(?:kostenfrei|unentgeltlich|ohne\s+Geb(?:ü|ue)hr)/i.test(paragraph.text)) return null;
      return {
        excerpt: paragraph.text.slice(0, 400),
        why: "Für den Datenexport wird eine gesonderte Gebühr verlangt; der EU Data Act verlangt einen effektiven, nicht wirtschaftlich behinderten Wechsel.",
        suggestion: "Export kostenfrei ermöglichen oder eine transparente, auf die tatsächlichen Kosten begrenzte Gebühr vereinbaren.",
      };
    },
  },
  {
    id: "ast_data_act_short_transition",
    title: "Wechselfrist unter 30 Tagen",
    knowledgeBaseId: "data_act_23_31",
    severity: "mittel",
    match({ paragraph }) {
      if (!/(?:Wechsel|Migration|Portierung|(?:Ü|Ue)bergang)/i.test(paragraph.text)) return null;
      const match = paragraph.text.match(/\b(\d{1,2})\s*(?:Tage|Kalendertage)\b/i);
      if (!match) return null;
      const days = Number(match[1]);
      if (days >= 30) return null;
      return {
        excerpt: paragraph.text.slice(0, 400),
        why: `Die Wechselunterstützung endet nach ${days} Tagen; Art. 25 EU Data Act sieht eine Übergangsfrist von mindestens 30 Tagen vor.`,
        suggestion: "Übergangsfrist auf mindestens 30 Tage verlängern und die Unterstützung während des gesamten Zeitraums zusichern.",
      };
    },
  },
];
