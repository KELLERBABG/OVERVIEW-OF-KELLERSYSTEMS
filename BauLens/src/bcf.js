/**
 * BauVisier - BIM Collaboration Format (BCF) Engine
 *
 * Writes BCF 2.1 as what Revit, ArchiCAD and Vectorworks actually open: a ZIP
 * archive (`*.bcfzip`) containing `bcf.version`, `project.bcfp` and one folder
 * per topic with `markup.bcf` and `viewpoint.bcfv`.
 *
 * The previous export produced a single JSON file named `.bcfjson`. No BIM tool
 * reads that format, so "direct bidirectional roundtrip" was a claim the file
 * could not keep. `exportBcfCollection` is kept for callers that persist the
 * collection as JSON (the IPC answer), and `buildBcfArchive` is the export.
 *
 * A viewpoint carries only what the engine knows. Compliance findings are
 * numbers, not coordinates, so a topic without a camera is written without
 * `<PerspectiveCamera>` - a camera at a hardcoded (10, -15, 12) would point at
 * nothing in the user's model and look like a real viewpoint.
 */

import { ENGINE_LABEL } from "./version.js";
import { createZip, stableGuid } from "./zip.js";

const XML_HEADER = '<?xml version="1.0" encoding="UTF-8"?>';

function escapeXml(value) {
  if (value === undefined || value === null) return "";
  return String(value)
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&apos;");
}

/**
 * Creates a BCF topic as a plain object (the JSON shape the IPC answer carries).
 *
 * @param {object} finding - Rule violation finding
 * @param {number} index - Finding index
 * @param {object} options - { createdAt, viewpoint }
 * @returns {object} BCF Topic
 */
export function createBcfTopic(finding, index = 1, options = {}) {
  const isFail = finding.status === "fail";
  const createdAt = options.createdAt || new Date().toISOString();
  const viewpoint = finding.viewpoint || options.viewpoint || null;

  return {
    guid: stableGuid("topic", finding.ruleId ?? "baurecht", index, finding.message ?? ""),
    topic_type: isFail ? "Clash / Violation" : "Warning / Review",
    topic_status: "Open",
    title: `[BauVisier] ${finding.ruleId ?? "Baurecht"}: ${String(finding.status ?? "warn").toUpperCase()}`,
    priority: isFail ? "Critical" : "Major",
    creation_date: createdAt,
    creation_author: `${ENGINE_LABEL} · Keller Systems`,
    description: finding.message ?? "",
    labels: ["Bauantrag", "Genehmigungsfähigkeit", finding.ruleId ?? "LBO"],
    viewpoint: viewpoint
      ? {
          perspective_camera: viewpoint.perspective_camera ?? null,
          lines: viewpoint.lines ?? [],
          components: viewpoint.components ?? null,
        }
      : null,
  };
}

/**
 * Converts all audit findings into a BCF issue collection (JSON shape).
 * @param {Array<object>} findings
 * @param {object} options
 * @returns {object} BCF collection
 */
export function exportBcfCollection(findings, options = {}) {
  const issues = (findings || [])
    .filter((f) => f.status === "fail" || f.status === "warn")
    .map((f, idx) => createBcfTopic(f, idx + 1, options));

  return {
    project: {
      name: "BauVisier BIM Compliance Audit",
      project_id: "BAUVISIER-BIM-001",
    },
    version: {
      version_id: "2.1",
    },
    topics: issues,
  };
}

function pointXml(name, point) {
  if (!point || !Number.isFinite(point.x) || !Number.isFinite(point.y) || !Number.isFinite(point.z)) return "";
  return `<${name}><X>${point.x}</X><Y>${point.y}</Y><Z>${point.z}</Z></${name}>`;
}

function viewpointXml(topic) {
  const viewpoint = topic.viewpoint;
  const camera = viewpoint?.perspective_camera;
  const lines = Array.isArray(viewpoint?.lines) ? viewpoint.lines : [];

  const cameraXml = camera
    ? `<PerspectiveCamera>` +
      pointXml("CameraViewPoint", camera.camera_view_point) +
      pointXml("CameraDirection", camera.camera_direction) +
      pointXml("CameraUpVector", camera.camera_up_vector) +
      `<FieldOfView>${Number(camera.field_of_view) || 60}</FieldOfView>` +
      `</PerspectiveCamera>`
    : "";

  const lineXml = lines
    .map(
      (line) =>
        `<Line>${pointXml("StartPoint", line.start_point)}${pointXml("EndPoint", line.end_point)}</Line>`
    )
    .join("");

  return (
    `${XML_HEADER}\n<VisualizationInfo Guid="${topic.guid}">\n` +
    `  <Components/>\n` +
    (cameraXml ? `  ${cameraXml}\n` : "") +
    (lineXml ? `  <Lines>${lineXml}</Lines>\n` : "") +
    `</VisualizationInfo>\n`
  );
}

function markupXml(topic, hasViewpoint) {
  const labels = topic.labels.map((label) => `<Label>${escapeXml(label)}</Label>`).join("");
  return (
    `${XML_HEADER}\n<Markup>\n` +
    `  <Topic Guid="${topic.guid}" TopicType="${escapeXml(topic.topic_type)}" ` +
    `TopicStatus="${escapeXml(topic.topic_status)}" Priority="${escapeXml(topic.priority)}">\n` +
    `    <Title>${escapeXml(topic.title)}</Title>\n` +
    `    <CreationDate>${escapeXml(topic.creation_date)}</CreationDate>\n` +
    `    <CreationAuthor>${escapeXml(topic.creation_author)}</CreationAuthor>\n` +
    `    <Description>${escapeXml(topic.description)}</Description>\n` +
    `    <Labels>${labels}</Labels>\n` +
    `  </Topic>\n` +
    (hasViewpoint ? `  <Viewpoints Guid="${topic.guid}"><Viewpoint>viewpoint.bcfv</Viewpoint></Viewpoints>\n` : "") +
    `</Markup>\n`
  );
}

const VERSION_XML =
  `${XML_HEADER}\n<Version VersionId="2.1" GenerateUuid="false">` +
  `<DetailedVersion>2.1</DetailedVersion></Version>\n`;

const PROJECT_XML =
  `${XML_HEADER}\n<ProjectExtension>\n` +
  `  <Project ProjectId="BAUVISIER-BIM-001" Name="BauVisier BIM Compliance Audit"/>\n` +
  `  <ExtensionSchema>https://github.com/buildingSMART/BCF-XML/tree/release_2_1</ExtensionSchema>\n` +
  `</ProjectExtension>\n`;

/**
 * Builds the BCF 2.1 archive Revit / ArchiCAD / Vectorworks open.
 *
 * @param {Array<object>} findings
 * @param {object} options - { createdAt }
 * @returns {Buffer} bytes of a `.bcfzip`
 */
export function buildBcfArchive(findings, options = {}) {
  const createdAt = options.createdAt || new Date().toISOString();
  const topics = exportBcfCollection(findings, { createdAt }).topics;

  const entries = [
    { name: "bcf.version", data: VERSION_XML },
    { name: "project.bcfp", data: PROJECT_XML },
  ];

  for (const topic of topics) {
    const folder = topic.guid;
    const hasViewpoint = Boolean(topic.viewpoint);
    entries.push({ name: `${folder}/markup.bcf`, data: markupXml(topic, hasViewpoint) });
    if (hasViewpoint) {
      entries.push({ name: `${folder}/viewpoint.bcfv`, data: viewpointXml(topic) });
    }
  }

  return createZip(entries);
}
