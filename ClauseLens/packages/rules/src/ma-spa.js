export const maSpaRules = [
  {
    id: "ast_spa_liability_cap_stack",
    title: "Haftungsobergrenze ohne Cap-Stacking-Regel",
    knowledgeBaseId: "bgb_307",
    severity: "mittel",
    match({ paragraph }) {
      if (!/(?:Haftungsobergrenze|Liability Cap|Kaufpreis|Escrow)/i.test(paragraph.text)) return null;
      if (!/(?:Haftung|Anspr(?:ü|ue)che)/i.test(paragraph.text)) return null;
      if (/(?:Aggregat|Gesamtsumme|in\s+der\s+Summe|Cap\s+Stacking|(?:ü|ue)bersteigt\s+nicht)/i.test(paragraph.text)) return null;
      if (!/\d{1,3}\s*%|\bEUR\b|\bEuro\b/i.test(paragraph.text)) return null;
      return {
        excerpt: paragraph.text.slice(0, 400),
        why: "Die Haftungsobergrenze nennt keine Aggregatsgrenze; ohne Cap-Stacking-Regel können Einzelcaps kumulativ über den Kaufpreis hinauslaufen.",
        suggestion: "Aggregatobergrenze und Anrechnungsreihenfolge (Escrow, W&I, Verkäuferhaftung) ausdrücklich regeln.",
      };
    },
  },
  {
    id: "ast_spa_knowledge_qualifier",
    title: "Wissensqualifikation ohne Definition",
    knowledgeBaseId: "bgb_307",
    severity: "mittel",
    match({ paragraph, doc }) {
      if (!/(?:nach\s+bestem\s+Wissen|Knowledge\s+Qualifier|kenntnis)/i.test(paragraph.text)) return null;
      if (doc.definitions.some((d) => /wissen|kenntnis/i.test(d.term))) return null;
      return {
        excerpt: paragraph.text.slice(0, 400),
        why: "Eine Wissensqualifikation wird verwendet, ohne den Wissensbegriff und den Wissenskreis zu definieren.",
        suggestion: "Wissensbegriff, Wissenskreis (Organe, Schlüsselpersonen) und den Zeitpunkt der Kenntnisnahme definieren.",
      };
    },
  },
];
