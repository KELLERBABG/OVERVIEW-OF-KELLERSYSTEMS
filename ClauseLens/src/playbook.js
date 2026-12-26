"use strict";

/**
 * Filesystem loader for playbooks. All evaluation logic lives in the
 * browser-safe `src/playbook-core.js`.
 */

import { readFileSync, existsSync, readdirSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import {
  PlaybookError,
  validatePlaybook,
  evaluatePlaybook,
  playbookHash,
} from "./playbook-core.js";

export { PlaybookError, validatePlaybook, evaluatePlaybook, playbookHash };

const HERE = path.dirname(fileURLToPath(import.meta.url));
export const PLAYBOOK_DIR = path.resolve(HERE, "..", "playbooks");

export function loadPlaybook(source) {
  if (source && typeof source === "object") return validatePlaybook(source);
  if (typeof source !== "string" || !source.trim()) {
    throw new PlaybookError("Playbook-Pfad oder -Objekt erforderlich.");
  }
  let file = source;
  if (!existsSync(file)) {
    const candidate = path.join(PLAYBOOK_DIR, `${source}.json`);
    if (existsSync(candidate)) file = candidate;
    else throw new PlaybookError(`Playbook nicht gefunden: ${source}`);
  }
  let parsed;
  try {
    parsed = JSON.parse(readFileSync(file, "utf8"));
  } catch (err) {
    throw new PlaybookError(`Playbook ${file} ist kein gültiges JSON: ${err.message}`);
  }
  return validatePlaybook(parsed);
}

export function listPlaybooks() {
  if (!existsSync(PLAYBOOK_DIR)) return [];
  return readdirSync(PLAYBOOK_DIR)
    .filter((name) => name.endsWith(".json"))
    .sort()
    .map((name) => {
      try {
        const book = loadPlaybook(path.join(PLAYBOOK_DIR, name));
        return {
          id: book.id,
          version: book.version,
          title: book.title,
          clauses: book.clauses.length,
          checklists: [...book.checklists],
          reviewStatus: book.reviewStatus,
          file: name,
        };
      } catch (err) {
        return { file: name, error: err.message };
      }
    });
}
