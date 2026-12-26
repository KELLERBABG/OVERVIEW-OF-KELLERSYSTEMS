export const aiActRules = [
  {
    id: "ast_ai_training_data_warranty_missing",
    title: "Keine Gewährleistung für Trainingsdatenrechte",
    knowledgeBaseId: "ai_act_50",
    severity: "mittel",
    match({ paragraph }) {
      if (!/(?:Trainingsdaten|Modelltraining|KI-Modell|AI-Modell)/i.test(paragraph.text)) return null;
      if (!/(?:Rechte|Lizenz|Freigabe|Warranty|Gew(?:ä|ae)hrleistung)/i.test(paragraph.text)) return null;
      if (/(?:s(?:ä|ae)mtliche\s+Rechte|freigegeben|unbedenklich|Rechtefreiheit)/i.test(paragraph.text)) return null;
      return {
        excerpt: paragraph.text.slice(0, 400),
        why: "Der Vertrag nennt Trainingsdaten, sichert aber keine Rechte an ihnen zu.",
        suggestion: "Zusicherung aufnehmen, dass Trainingsdaten rechtmäßig genutzt werden dürfen und keine Rechte Dritter verletzen.",
      };
    },
  },
  {
    id: "ast_ai_transparency_missing",
    title: "Keine Transparenz- oder Kennzeichnungspflicht",
    knowledgeBaseId: "ai_act_50",
    severity: "niedrig",
    match({ paragraph }) {
      if (!/(?:KI-System|AI-System|generativ|Chatbot)/i.test(paragraph.text)) return null;
      if (/(?:Transparenz|Kennzeichnung|Hinweis|Offenlegung|Art\.\s*50)/i.test(paragraph.text)) return null;
      return {
        excerpt: paragraph.text.slice(0, 400),
        why: "Für ein KI-System fehlt eine Transparenz- oder Kennzeichnungspflicht; Art. 50 EU AI Act verlangt sie für bestimmte Systeme.",
        suggestion: "Transparenzhinweis und Kennzeichnungspflicht für KI-generierte Inhalte ausdrücklich regeln.",
      };
    },
  },
];
