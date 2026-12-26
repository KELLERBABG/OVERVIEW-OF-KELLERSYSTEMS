export const employmentRules = [
  {
    id: "ast_employment_short_forfeiture",
    title: "Ausschlussfrist unter drei Monaten",
    knowledgeBaseId: "bgb_307",
    severity: "hoch",
    match({ paragraph }) {
      if (!/(?:Ausschlussfrist|Verfall|verf(?:ä|ae)llt)/i.test(paragraph.text)) return null;
      if (!/(?:Anspr(?:ü|ue)che|Anspruch)/i.test(paragraph.text)) return null;
      const match = paragraph.text.match(/\b(?:innerhalb\s+von\s+)?(\d{1,2})\s*(?:Monate|Wochen)\b/i);
      if (!match) return null;
      const months = /Woche/i.test(match[0]) ? Number(match[1]) / 4.3 : Number(match[1]);
      if (months >= 3) return null;
      return {
        excerpt: paragraph.text.slice(0, 400),
        why: "Die Ausschlussfrist liegt unter drei Monaten und ist für Arbeitsverträge regelmäßig unangemessen kurz.",
        suggestion: "Ausschlussfrist von mindestens drei Monaten vorsehen und Vorsatz sowie Mindestlohnansprüche ausnehmen.",
      };
    },
  },
  {
    id: "ast_employment_blanket_overtime",
    title: "Pauschale Abgeltung aller Überstunden",
    knowledgeBaseId: "bgb_307",
    severity: "mittel",
    match({ paragraph }) {
      if (!/(?:Ü|Ue)berstunden/i.test(paragraph.text)) return null;
      if (!/(?:pauschal|abgegolten|mit\s+dem\s+Gehalt)/i.test(paragraph.text)) return null;
      if (/(?:maximal|h(?:ö|oe)chstens)\s+\d+\s*(?:Stunden|pro\s+Monat)/i.test(paragraph.text)) return null;
      return {
        excerpt: paragraph.text.slice(0, 400),
        why: "Alle Überstunden werden pauschal abgegolten, ohne eine Obergrenze zu nennen.",
        suggestion: "Pauschale auf ein konkretes monatliches Stundenvolumen begrenzen; darüber hinausgehende Stunden gesondert vergüten.",
      };
    },
  },
];
