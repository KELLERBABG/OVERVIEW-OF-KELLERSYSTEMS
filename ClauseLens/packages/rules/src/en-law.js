export const enLawRules = [
  {
    id: "ast_en_exclusive_remedy",
    title: "Exclusive remedy excludes statutory rights",
    knowledgeBaseId: "bgb_307",
    severity: "mittel",
    match({ paragraph }) {
      if (!/exclusive\s+remedy/i.test(paragraph.text)) return null;
      if (/(?:fraud|wilful\s+misconduct|death|personal\s+injury|gross\s+negligence)/i.test(paragraph.text)) return null;
      return {
        excerpt: paragraph.text.slice(0, 400),
        why: "The exclusive-remedy wording leaves no room for statutory or fraud-based claims.",
        suggestion: "Carve out fraud, wilful misconduct, death/personal injury and gross negligence from the exclusive remedy.",
      };
    },
  },
  {
    id: "ast_en_liability_uncapped_asymmetry",
    title: "Uncapped indemnity despite liability cap",
    knowledgeBaseId: "bgb_307",
    severity: "hoch",
    match({ paragraph }) {
      if (!/indemnif/i.test(paragraph.text)) return null;
      if (!/(?:uncapped|unlimited|without\s+limit)/i.test(paragraph.text)) return null;
      return {
        excerpt: paragraph.text.slice(0, 400),
        why: "An uncapped indemnity sits outside the liability cap and concentrates third-party IP risk on one party.",
        suggestion: "Bring the indemnity under an aggregate cap or exclude it from the cap only for third-party IP infringement, with reciprocal protection.",
      };
    },
  },
];
