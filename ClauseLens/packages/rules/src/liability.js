// Liability rules operate on a whole paragraph subtree, so a carve-out in the
// same clause ("außer bei Vorsatz") is visible and prevents a false positive.
export const liabilityRules = [
  {
    id: "ast_liability_blanket_exclusion",
    title: "Pauschale Haftungsfreizeichnung",
    knowledgeBaseId: "bgb_309_7",
    severity: "hoch",
    match({ paragraph }) {
      const text = paragraph.text;
      if (!/\bHaftung\b/i.test(text)) return null;
      if (!/\b(?:ausgeschlossen|nicht\s+(?:gehaftet|haftbar)|keine\s+Haftung|freigezeichnet)\b/i.test(text)) return null;
      // Carve-outs keep the clause lawful; a paragraph-level check avoids the
      // classic sentence-isolated false positive.
      if (/\b(?:Vorsatz|grobe\s+Fahrl(?:ä|ae)ssigkeit|Leben,\s*(?:den\s*)?K(?:ö|oe)rper|Kardinalpflicht|wesentliche\s+Vertragspflicht)\b/i.test(text)) {
        return null;
      }
      return {
        excerpt: firstSentence(text, /Haftung/i),
        why: "Die Klausel schließt die Haftung aus, ohne die gesetzlich zwingenden Carve-outs für Vorsatz, grobe Fahrlässigkeit und Personenschäden zu nennen.",
        suggestion: "Haftung für Vorsatz, grobe Fahrlässigkeit und Personenschäden unbeschränkt lassen; im Übrigen auf den vertragstypischen, vorhersehbaren Schaden begrenzen.",
      };
    },
  },
  {
    id: "ast_liability_cap_below_fees",
    title: "Haftungsdeckel unterhalb der Jahresvergütung",
    knowledgeBaseId: "bgb_307",
    severity: "mittel",
    match({ paragraph }) {
      const match = paragraph.text.match(/\b(?:begrenzt|beschr(?:ä|ae)nkt|gedeckelt)\b[^.]{0,120}?(\d{1,3})\s*%/i);
      if (!match) return null;
      const percent = Number(match[1]);
      if (!Number.isFinite(percent) || percent >= 100) return null;
      if (/\b(?:Vorsatz|grobe\s+Fahrl(?:ä|ae)ssigkeit)\b/i.test(paragraph.text) === false) return null;
      return {
        excerpt: firstSentence(paragraph.text, /begrenzt|beschr(?:ä|ae)nkt|gedeckelt/i),
        why: `Der Haftungsdeckel liegt bei ${percent} % der Bezugsgröße und damit unter der im Playbook vorgesehenen Jahresvergütung.`,
        suggestion: "Deckel auf mindestens 100 % der Jahresvergütung anheben; Datenverlust und Vertraulichkeitsverletzungen separat absichern.",
      };
    },
  },
];

function firstSentence(text, pattern) {
  const parts = text.split(/(?<=[.!?])\s+/);
  return (parts.find((part) => pattern.test(part)) || parts[0] || text).slice(0, 400);
}
