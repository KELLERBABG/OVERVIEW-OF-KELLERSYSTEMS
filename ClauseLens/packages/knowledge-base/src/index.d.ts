export interface Norm {
  id: string;
  citation: string;
  title: string;
  instrument: string;
  status: string;
  reviewStatus: "pending_volljurist" | "volljurist_signed_off";
  signoffDate: string | null;
}

export interface Docket {
  id: string;
  court: string;
  docket: string;
  date: string | null;
  holdingSummary: string | null;
  reviewStatus: "pending_volljurist" | "volljurist_signed_off";
  note: string;
}

export interface DraftingClause {
  id: string;
  knowledgeBaseId: string;
  language: string;
  preferred: string;
  fallback: string;
  walkAway: string;
  reviewStatus: "draft_pending_volljurist" | "volljurist_signed_off";
}

export const KB_VERSION: string;
export const NORMS: readonly Norm[];
export const DOCKETS: readonly Docket[];
export const DRAFTING_CLAUSES: readonly DraftingClause[];
export function findNorm(id: string): Norm | null;
export function assertKnownNorm(id: string): Norm;
export function citationFor(id: string): string | null;
export function searchNorms(query: string): Norm[];
export function findDocket(docket: string): Docket | null;
export function isKnownCitation(citation: string): boolean;
export function kbStats(): { version: string; norms: number; dockets: number; draftingClauses: number; signedOff: number; pendingReview: number };
