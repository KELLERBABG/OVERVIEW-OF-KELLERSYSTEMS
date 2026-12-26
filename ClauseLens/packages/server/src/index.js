// Facade for the existing hardened server. The module boundary is stable while
// the HTTP implementation still lives in src/server.js.
export { startServer } from "../../../src/server.js";
