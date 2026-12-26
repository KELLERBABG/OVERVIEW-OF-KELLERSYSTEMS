import { test, describe } from 'node:test';
import assert from 'node:assert';
import { LetterExtractor, calculateStatutoryDeadline, redactPII } from './extractor.ts';

describe('BriefHelfer / AmtFlow Document Intelligence', () => {
  test('correctly understands Versicherungsnummernachweis (DRV) with zero deadline', () => {
    const rawRVNR = `
      Deutsche Rentenversicherung Bund
      10709 Berlin
      
      Versicherungsnummernachweis
      
      Ihre Versicherungsnummer: 12 150896 M 014
      Vorname: Lukas
      Nachname: Mustermann
      
      Sehr geehrter Herr Mustermann,
      dieses Schreiben ist Ihr offizieller Nachweis über Ihre vergebene Versicherungsnummer.
      Bitte legen Sie dieses Dokument Ihrem Arbeitgeber bei Aufnahme einer Beschäftigung vor.
    `;

    const meta = LetterExtractor.extractMetadata(rawRVNR, new Date(2026, 7, 25));
    assert.strictEqual(meta.senderAuthority, "Deutsche Rentenversicherung (DRV)");
    assert.strictEqual(meta.socialSecurityNumber, "12 150896 M 014");
    assert.strictEqual(meta.documentType, "Versicherungsnummernachweis (Sozialversicherung)");
    assert.strictEqual(meta.deadlineDate, null);
    assert.strictEqual(meta.daysRemaining, null);
    assert.strictEqual(meta.urgencyLevel, "INFO");
    assert.strictEqual(meta.isActionRequired, false);
    assert.ok(meta.simpleSummary.includes("Sozialversicherungsnummer"));
    assert.ok(meta.actionList.some(a => a.includes("Arbeitgeber")));
  });

  test('accurately identifies Steuer-ID and classifies as informational with no deadline', () => {
    const rawBZSt = `
      Bundeszentralamt für Steuern
      53221 Bonn
      
      Mitteilung über die Zuteilung der Identifikationsnummer nach § 139b der Abgabenordnung (AO)
      
      Ihre Identifikationsnummer: 42 819 304 912
      
      Sehr geehrte(r) Bürger(in),
      die oben genannte Identifikationsnummer wurde Ihnen dauerhaft zugeteilt.
      Bitte bewahren Sie dieses Schreiben sorgfältig auf.
    `;

    const meta = LetterExtractor.extractMetadata(rawBZSt, new Date(2026, 7, 25));
    assert.strictEqual(meta.senderAuthority, "Bundeszentralamt für Steuern (BZSt)");
    assert.strictEqual(meta.taxId, "42 819 304 912");
    assert.strictEqual(meta.documentType, "Zuteilung der Steuer-Identifikationsnummer (IdNr)");
    assert.strictEqual(meta.deadlineDate, null);
    assert.strictEqual(meta.daysRemaining, null);
    assert.strictEqual(meta.urgencyLevel, "INFO");
    assert.strictEqual(meta.isActionRequired, false);
  });

  test('extracts Jobcenter metadata and deadline accurately when present', () => {
    const rawJobcenter = `
      Jobcenter Berlin Mitte
      Aktenzeichen: BG-98213-4412
      Aufforderung zur Mitwirkung
      Bitte reichen Sie Ihre Mietbescheinigung bis zum 08.09.2026 ein.
    `;

    const meta = LetterExtractor.extractMetadata(rawJobcenter, new Date(2026, 7, 25));
    assert.strictEqual(meta.senderAuthority, "Jobcenter / Agentur für Arbeit");
    assert.strictEqual(meta.referenceNumber, "BG-98213-4412");
    assert.strictEqual(meta.deadlineDate, "08.09.2026");
    assert.strictEqual(meta.isActionRequired, true);
    assert.strictEqual(meta.urgencyLevel, "MEDIUM");
  });

  test('calculates statutory deadline: 3-day Bekanntgabefiktion plus one month, rolled per § 193 BGB', () => {
    // Issued Mon 2026-08-03 -> notified Thu 2026-08-06 -> period ends 2026-09-06 (Sun) -> rolled to Mon 2026-09-07
    const r = calculateStatutoryDeadline(new Date(2026, 7, 3));
    assert.strictEqual(r.notificationDate, '2026-08-06');
    assert.strictEqual(r.deadlineDate, '2026-09-07');
  });

  test('rolls a deadline falling on a Saturday to the following Monday', () => {
    // Issued Fri 2026-05-29 -> notified Mon 2026-06-01 -> period (from 02.06.) ends Wed 2026-07-01 (working day).
    const r = calculateStatutoryDeadline(new Date(2026, 4, 29));
    assert.strictEqual(r.notificationDate, '2026-06-01');
    assert.strictEqual(r.deadlineDate, '2026-07-01');
    // Issued Sat 2026-06-20 -> notified Tue 2026-06-23 -> period ends Thu 2026-07-23 (working day)
    const s = calculateStatutoryDeadline(new Date(2026, 5, 20));
    assert.strictEqual(s.notificationDate, '2026-06-23');
    assert.strictEqual(s.deadlineDate, '2026-07-23');
    // Issued Thu 2026-01-01 (holiday) -> notified Sun 2026-01-04 -> rolled to Mon 2026-01-05
    const h = calculateStatutoryDeadline(new Date(2026, 0, 1));
    assert.strictEqual(h.notificationDate, '2026-01-05');
  });

  test('redacts IBAN, e-mail and phone numbers', () => {
    const { redactedText, redactions } = redactPII(
      'IBAN DE89 3704 0044 0532 0130 00, mail max@example.de, Tel. 030 1234567'
    );
    assert.ok(!redactedText.includes('DE89'));
    assert.ok(!redactedText.includes('max@example.de'));
    assert.ok(!redactedText.includes('1234567'));
    assert.ok(redactedText.includes('[REDACTED:IBAN]'));
    assert.ok(redactedText.includes('[REDACTED:EMAIL]'));
    assert.ok(redactions.some(r => r.type === 'IBAN' && r.count === 1));
  });
});
