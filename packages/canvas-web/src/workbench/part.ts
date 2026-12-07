/**
 * Base dos controllers/views do workbench: cada parte recebe o contexto compartilhado
 * (estado + demais partes) e não guarda referências ao `Workbench`.
 */

import type { WorkbenchContext } from './context';
import type { WorkbenchState } from './state';

export abstract class WorkbenchPart {
  constructor(protected readonly ctx: WorkbenchContext) {}

  /** Estado mutável compartilhado (`ctx.state`). */
  protected get s(): WorkbenchState {
    return this.ctx.state;
  }
}
