import { CLI_DOWNLOAD_URL } from './constants.js';

/** Orientação anexada aos erros de CLI ausente ou antiga (fica sem `child_process`: o host web também importa este arquivo). */
export const INSTALL_HELP = `The dbml CLI ships with the DB Modeling desktop app (and updates with it) and is also available as a standalone download; get it from ${CLI_DOWNLOAD_URL} and make sure dbml is on PATH, or set "dbmodeling.cliPath".`;

/** A CLI não existe (ou não é executável) no caminho usado; a UI oferece o download. */
export class CliNotFoundError extends Error {
  constructor(cliPath: string) {
    super(`The dbml CLI ("${cliPath}") was not found. ${INSTALL_HELP}`);
  }
}
