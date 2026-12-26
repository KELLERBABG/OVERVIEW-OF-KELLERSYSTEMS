export const doraRules = [
  {
    id: "ast_dora_exit_missing",
    title: "Keine Ausstiegsstrategie bei IKT-Dienstleistung",
    knowledgeBaseId: "dora_30",
    severity: "hoch",
    match({ paragraph, doc }) {
      if (!/(?:IKT|IT-?Dienstleistung|Cloud|Rechenzentrum)/i.test(doc.rawText)) return null;
      if (!/(?:Ausstieg|Exit|Beendigungsunterst(?:ü|ue)tzung|Transition)/i.test(paragraph.text)) return null;
      if (!/(?:nicht|keine|ausgeschlossen|nicht\s+vorgesehen)/i.test(paragraph.text)) return null;
      return {
        excerpt: paragraph.text.slice(0, 400),
        why: "Die Vereinbarung schließt eine Ausstiegsunterstützung aus; Art. 30 Abs. 3 lit. f DORA verlangt eine Ausstiegsstrategie.",
        suggestion: "Beendigungsunterstützung, Datenrückgabe und Übergangsfrist von mindestens 30 Tagen ausdrücklich regeln.",
      };
    },
  },
  {
    id: "ast_dora_audit_chain",
    title: "Auditrecht endet beim direkten Vertragspartner",
    knowledgeBaseId: "dora_30",
    severity: "mittel",
    match({ paragraph }) {
      if (!/(?:Audit|Pr(?:ü|ue)fungsrecht|Einsichtsrecht)/i.test(paragraph.text)) return null;
      if (!/(?:nur|ausschlie(?:ß|ss)lich)\b[^.]{0,80}\b(?:Auftragnehmer|Anbieter|Dienstleister)\b/i.test(paragraph.text)) return null;
      return {
        excerpt: paragraph.text.slice(0, 400),
        why: "Das Auditrecht ist auf den direkten Vertragspartner begrenzt und erfasst die Sub-Outsourcing-Kette nicht.",
        suggestion: "Audit- und Einsichtsrechte auf Unterauftragnehmer erstrecken und die Weitergabe der Pflichten vertraglich absichern.",
      };
    },
  },
];
