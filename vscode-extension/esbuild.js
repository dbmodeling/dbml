import * as esbuild from 'esbuild';
import * as fs from 'fs';
import * as path from 'path';

const isProduction = process.argv.includes('--production');
const isWatch = process.argv.includes('--watch');

// Codicons locais (ticket 05): o CSS referencia a fonte por caminho relativo, então os dois ficam lado a lado em dist/.
const CODICONS_DIST = 'node_modules/@vscode/codicons/dist';
const CODICON_FILES = ['codicon.css', 'codicon.ttf'];

function copyCodicons() {
  const missing = CODICON_FILES.filter((file) => !fs.existsSync(path.join(CODICONS_DIST, file)));
  if (missing.length) {
    // TODO(ticket 05): adicionar `@vscode/codicons` (versão exata) às devDependencies e ligar WEBVIEW_CODICONS_BUNDLED.
    console.warn(`! @vscode/codicons ausente (${CODICONS_DIST}); ícones não empacotados.`);
    return;
  }
  for (const file of CODICON_FILES) fs.copyFileSync(path.join(CODICONS_DIST, file), path.join('dist', file));
  console.log('✓ Codicons copiados para dist/');
}

async function main() {
  const wasmSrc = path.resolve('../packages/canvas-web/src/wasm/dbml_wasm_bg.wasm');
  const wasmJsSrc = path.resolve('../packages/canvas-web/src/wasm/dbml_wasm.js');
  const missing = [wasmSrc, wasmJsSrc].filter((file) => !fs.existsSync(file));
  if (missing.length) {
    throw new Error(`Missing build prerequisites:\n${missing.join('\n')}\nBuild Wasm first (from the repository root: ./scripts/sync-build.sh).`);
  }
  // Garante existência de dist/
  if (!fs.existsSync('dist')) {
    fs.mkdirSync('dist', { recursive: true });
  }
  // Garante que nenhuma saída legada do canvas-web sobreviva em dist/
  const legacyBundle = path.join('dist', 'canvas-web.js');
  if (fs.existsSync(legacyBundle)) fs.unlinkSync(legacyBundle);

  // Gera o bundle Wasm embutido
  const wasmBuffer = fs.readFileSync(wasmSrc);
  const wasmBase64 = wasmBuffer.toString('base64');
  let jsCode = fs.readFileSync(wasmJsSrc, 'utf-8');
  jsCode = jsCode.replace(/export\s+\{([^}]+)\};?/g, '');
  jsCode = jsCode.replace(/export\s+function\s+/g, 'function ');
  jsCode = jsCode.replace(/export\s+class\s+/g, 'class ');
  jsCode = jsCode.replace(/\/\* @ts-self-types[^*]*\*\//g, '');
  // `import.meta` é erro de sintaxe em <script> clássico; o Wasm é instanciado via initSync (bytes embutidos)
  jsCode = jsCode.replace(/new URL\('dbml_wasm_bg\.wasm', import\.meta\.url\)/g, 'undefined');

  const wasmBundle = `(function() {
    ${jsCode}
    const base64Data = "${wasmBase64}";
    const binaryString = atob(base64Data);
    const bytes = new Uint8Array(binaryString.length);
    for (let i = 0; i < binaryString.length; i++) {
      bytes[i] = binaryString.charCodeAt(i);
    }
    const __dbmInstance = initSync({ module: bytes });
    window.DbModelingParser = {
      parse_and_analyze: parse_and_analyze,
      apply_command: apply_command,
      format_dbml: format_dbml,
      compute_layout: compute_layout,
      compute_scene: compute_scene,
      layout_metrics: layout_metrics,
      table_colors: table_colors,
      route_edges: route_edges,
      Session: Session,
      swap_dbml_lines: swap_dbml_lines,
      copy_tables: copy_tables,
      arrange_cards: arrange_cards,
      snap_drag_rect: snap_drag_rect,
      copy_offset: copy_offset,
      export_sql_ddl: export_sql_ddl,
      query_records: query_records,
      import_sql_ddl: import_sql_ddl,
      wasmInstance: __dbmInstance
    };
  })();`;
  fs.writeFileSync('dist/dbml-wasm.bundle.js', wasmBundle);
  // O host (importar SQL, exportar texto) instancia o mesmo Wasm; lê este arquivo via workspace.fs.
  fs.copyFileSync(wasmSrc, 'dist/dbml_wasm_bg.wasm');
  console.log('✓ Bundle Wasm embutido gerado em dist/dbml-wasm.bundle.js');
  copyCodicons();
  const common = {
    bundle: true,
    format: 'cjs',
    minify: isProduction,
    sourcemap: !isProduction,
    sourcesContent: false,
    external: ['vscode'],
    logLevel: 'info',
  };
  // Hosts (Node e web): o JS gerado pelo wasm-bindgen entra no bundle; o `.wasm` fica em dist/.
  // `import.meta.url` só serve ao caminho `init()` assíncrono, que o host não usa (usa `initSync`).
  const hostCore = {
    alias: { 'dbml-wasm-glue': wasmJsSrc },
    define: { 'import.meta.url': '"file:///"' },
  };
  // Extension host Node (desktop/remoto) e extension host web (vscode.dev); o web não inclui child_process.
  const contexts = await Promise.all([
    esbuild.context({ ...common, ...hostCore, entryPoints: ['src/extension.ts'], platform: 'node', outfile: 'dist/extension.cjs' }),
    esbuild.context({ ...common, ...hostCore, entryPoints: ['src/extension.web.ts'], platform: 'browser', outfile: 'dist/extension.web.js' }),
    // Componente de webview próprio (ADR 0012): script clássico (IIFE) no navegador do webview.
    esbuild.context({
      ...common,
      format: 'iife',
      entryPoints: ['webview/main.ts'],
      platform: 'browser',
      target: 'es2022',
      outfile: 'dist/diagram.js',
    }),
    // View Properties (ticket 13): entrada própria reutilizando o InspectorView.
    esbuild.context({
      ...common,
      format: 'iife',
      entryPoints: ['webview/properties.ts'],
      platform: 'browser',
      target: 'es2022',
      outfile: 'dist/properties.js',
    }),
    // View do agente ACP (ADR 0015): sem Wasm, só o redutor compartilhado e o DOM.
    esbuild.context({
      ...common,
      format: 'iife',
      entryPoints: ['webview/agent.ts'],
      platform: 'browser',
      target: 'es2022',
      outfile: 'dist/agent.js',
    }),
  ]);

  if (isWatch) {
    await Promise.all(contexts.map((c) => c.watch()));
    console.log('Assistindo alterações em modo watch...');
  } else {
    for (const c of contexts) {
      await c.rebuild();
      await c.dispose();
    }
  }
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
