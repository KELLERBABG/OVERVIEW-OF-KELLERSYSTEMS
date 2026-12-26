export interface Sentence {
  id: string;
  text: string;
  start: number;
  end: number;
}

export interface ListItem {
  index: number;
  marker: string;
  text: string;
  textWithChapeau: string;
}

export interface Paragraph {
  id: string;
  index: number;
  text: string;
  chapeau: string | null;
  listItems: ListItem[];
  sentences: Sentence[];
}

export interface Section {
  id: string;
  number: string | null;
  heading: string;
  level: number;
  start: number;
  end: number;
  paragraphs: Paragraph[];
}

export interface Definition {
  term: string;
  definition: string;
  sectionId: string;
  paragraphId: string;
}

export interface Reference {
  raw: string;
  kind: "paragraph" | "annex" | "clause";
  section?: string;
  abs?: number | null;
  satz?: number | null;
  annex?: string;
  clause?: string;
  sectionId: string;
  paragraphId: string;
  resolvedSectionId: string | null;
  resolved: boolean;
  scope: "internal" | "external";
}

export interface LegalDocument {
  id: string;
  title: string | null;
  rawText: string;
  sections: Section[];
  definitions: Definition[];
  references: Reference[];
  meta: {
    sections: number;
    paragraphs: number;
    sentences: number;
    definitions: number;
    references: number;
  };
}

export function parseDocument(input: string, options?: { id?: string; title?: string }): LegalDocument;
export function segmentSentenceText(text: string): Array<{ text: string; start: number; end: number }>;
export function resolveReferences(doc: LegalDocument): Reference[];
export function findSection(doc: LegalDocument, number: string): Section | null;
export function findAnnex(doc: LegalDocument, number: string | number): Section | null;
export function sectionText(section: Section | null): string;
export function chapeauParagraphs(doc: LegalDocument): Array<{ section: Section; paragraph: Paragraph }>;
