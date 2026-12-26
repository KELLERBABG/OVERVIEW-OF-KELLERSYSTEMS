export const terminationRules = [
  {
    id: "ast_auto_renewal_long",
    title: "Überlange automatische Verlängerung",
    knowledgeBaseId: "bgb_309_9b",
    severity: "mittel",
    match({ paragraph }) {
      if (!/verl(?:ä|ae)nger/i.test(paragraph.text)) return null;
      const match = paragraph.text.match(/\b(?:24|36|48|60)\s*Monate\b/i);
      if (!match) return null;
      const months = Number(match[0]);
      if (months < 24) return null;
      return {
        excerpt: paragraph.text.slice(0, 400),
        why: `Die automatische Verlängerung bindet den Vertragspartner für ${months} Monate. Im B2B-Verkehr ist das oberhalb von 24 Monaten regelmäßig unangemessen.`,
        suggestion: "Verlängerung auf höchstens zwölf Monate begrenzen und eine Kündigungsfrist von drei Monaten zum Laufzeitende vorsehen.",
      };
    },
  },
  {
    id: "ast_termination_waiver",
    title: "Ausschluss des Kündigungsrechts aus wichtigem Grund",
    knowledgeBaseId: "bgb_307",
    severity: "hoch",
    match({ paragraph }) {
      if (!/K(?:ü|ue)ndigung/i.test(paragraph.text)) return null;
      if (!/(?:ausgeschlossen|verzichtet|nicht\s+zul(?:ä|ae)ssig)/i.test(paragraph.text)) return null;
      if (/(?:wichtiger\s+Grund|au(?:ß|ss)erordentlich)/i.test(paragraph.text)) return null;
      return {
        excerpt: paragraph.text.slice(0, 400),
        why: "Das Kündigungsrecht wird pauschal ausgeschlossen, ohne den gesetzlichen Kündigungsgrund aus wichtigem Grund zu erhalten.",
        suggestion: "Das Recht zur außerordentlichen Kündigung aus wichtigem Grund ausdrücklich vorbehalten.",
      };
    },
  },
];
