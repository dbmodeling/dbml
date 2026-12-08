import {
  EXPORT_ENCODING,
  EXPORT_IMAGE_FORMAT,
  type ExportDataBody,
  type ExportImageFormat,
} from '../shared/protocol.js';
import {
  ATTR,
  CLS,
  DRAW,
  EXPORT_ERROR,
  EXPORT_IMAGE,
  EXPORT_OMITTED_RULE_MARKERS,
  EXPORT_THEME_FALLBACK,
  SVG_NS,
  SVG_TAG,
  XML_ESCAPES,
} from './constants.js';
import type { SceneModel } from './scene-model.js';
import { SceneRenderer } from './scene-renderer.js';
import type { Rect, Size } from './scene-types.js';
import { DIAGRAM_STYLE_RULES, THEME_VAR } from './styles.js';

/** Formatos que passam por canvas (o SVG sai direto como texto). */
export type RasterFormat = typeof EXPORT_IMAGE_FORMAT.PNG | typeof EXPORT_IMAGE_FORMAT.JPEG;

/** SVG (texto) + tamanho em px -> bitmap codificado em base64 (sem o prefixo `data:`). */
export type Rasterizer = (svg: string, size: Size, format: RasterFormat) => Promise<string>;

/** O que a exportação precisa do ambiente do webview. */
export interface ExportEnv {
  doc: Document;
  /** Valor já resolvido de uma variável CSS (ex.: `--dbm-fg`); vazio se não existir. */
  cssVar(name: string): string;
  rasterize: Rasterizer;
}

/** Subconjunto de `Element` que o serializador lê (também satisfeito pelo DOM falso dos testes). */
interface XmlNode {
  tagName: string;
  attributes: ArrayLike<{ name: string; value: string }>;
  children: ArrayLike<XmlNode>;
  textContent: string | null;
}

const escapeXml = (text: string): string => text.replace(EXPORT_IMAGE.XML_ESCAPE_PATTERN, (ch) => XML_ESCAPES[ch]);
const CSS_VAR_PATTERN = /var\((--[\w-]+)\)/g;

function serialize(node: XmlNode): string {
  const attrs = Array.from(node.attributes, (a) => ` ${a.name}="${escapeXml(a.value)}"`).join('');
  const children = Array.from(node.children);
  const inner = children.length > 0 ? children.map(serialize).join('') : escapeXml(node.textContent ?? '');
  return `<${node.tagName}${attrs}>${inner}</${node.tagName}>`;
}

export interface ExportSvg {
  svg: string;
  width: number;
  height: number;
}

/**
 * SVG autônomo do diagrama inteiro (todos os cartões, sem recorte de viewport). As variáveis
 * `--dbm-*` viram as cores resolvidas do tema atual: o arquivo fica igual fora do VS Code.
 */
export function buildExportSvg(model: SceneModel, env: ExportEnv): ExportSvg {
  const renderer = new SceneRenderer(env.doc, { interactive: false });
  renderer.render(model);
  const world = Array.from(renderer.svg.children as unknown as ArrayLike<XmlNode & Element>).find(
    (child) => child.getAttribute(ATTR.CLASS) === CLS.WORLD
  );
  if (!world) throw new Error(EXPORT_ERROR.NO_SCENE);

  const theme = (name: string): string => env.cssVar(name).trim() || EXPORT_THEME_FALLBACK[name] || '';
  const css = [
    ...DIAGRAM_STYLE_RULES.filter((rule) => !EXPORT_OMITTED_RULE_MARKERS.some((marker) => rule.includes(marker)))
      .map((rule) => rule.replace(CSS_VAR_PATTERN, (_match, name: string) => theme(name))),
    `${SVG_TAG.SVG} { font-family: ${theme(THEME_VAR.FONT_UI)}; font-size: ${DRAW.FONT_UI}px; }`,
  ].join('\n');

  const bounds: Rect = model.bounds ?? { x: 0, y: 0, w: 0, h: 0 };
  const pad = EXPORT_IMAGE.PADDING_PX;
  const box: Rect = { x: bounds.x - pad, y: bounds.y - pad, w: bounds.w + 2 * pad, h: bounds.h + 2 * pad };
  const background = `<${SVG_TAG.RECT} ${ATTR.X}="${box.x}" ${ATTR.Y}="${box.y}" ${ATTR.WIDTH}="${box.w}" ${ATTR.HEIGHT}="${box.h}" ${ATTR.FILL}="${escapeXml(theme(THEME_VAR.CANVAS_BG))}"/>`;
  const root =
    `<${SVG_TAG.SVG} ${EXPORT_IMAGE.XMLNS}="${SVG_NS}" ${EXPORT_IMAGE.VIEW_BOX}="${box.x} ${box.y} ${box.w} ${box.h}"` +
    ` ${ATTR.WIDTH}="${box.w}" ${ATTR.HEIGHT}="${box.h}">`;
  const svg =
    `${EXPORT_IMAGE.XML_PROLOG}${root}<${SVG_TAG.STYLE}>${escapeXml(css)}</${SVG_TAG.STYLE}>` +
    `${background}${serialize(world)}</${SVG_TAG.SVG}>`;
  return { svg, width: box.w, height: box.h };
}

/**
 * Gera a imagem pedida pelo host. Nunca lança: a falha volta no próprio corpo da resposta
 * (`error`), para o host mostrar o motivo.
 */
export async function exportDiagramImage(
  format: ExportImageFormat,
  model: SceneModel | undefined,
  env: ExportEnv
): Promise<ExportDataBody> {
  try {
    if (!model) throw new Error(EXPORT_ERROR.NO_SCENE);
    const { svg, width, height } = buildExportSvg(model, env);
    if (format === EXPORT_IMAGE_FORMAT.SVG) return { format, encoding: EXPORT_ENCODING.TEXT, data: svg };
    const data = await env.rasterize(svg, { w: width, h: height }, format);
    if (!data) throw new Error(EXPORT_ERROR.EMPTY_IMAGE);
    return { format, encoding: EXPORT_ENCODING.BASE64, data };
  } catch (error) {
    return { format, error: error instanceof Error ? error.message : String(error) };
  }
}

/** Rasteriza com `<img>` + `<canvas>` do próprio webview (sem dependências). */
export function browserRasterizer(doc: Document): Rasterizer {
  return (svg, size, format) =>
    new Promise<string>((resolve, reject) => {
      const scale = Math.min(EXPORT_IMAGE.RASTER_SCALE, EXPORT_IMAGE.MAX_RASTER_PX / Math.max(size.w, size.h, 1));
      const img = doc.createElement(EXPORT_IMAGE.TAG_IMG);
      img.onerror = () => reject(new Error(EXPORT_ERROR.IMAGE_LOAD));
      img.onload = () => {
        const canvas = doc.createElement(EXPORT_IMAGE.TAG_CANVAS);
        canvas.width = Math.max(1, Math.round(size.w * scale));
        canvas.height = Math.max(1, Math.round(size.h * scale));
        const ctx = canvas.getContext(EXPORT_IMAGE.CONTEXT_2D);
        if (!ctx) {
          reject(new Error(EXPORT_ERROR.NO_CANVAS));
          return;
        }
        ctx.drawImage(img, 0, 0, canvas.width, canvas.height);
        const mime = format === EXPORT_IMAGE_FORMAT.JPEG ? EXPORT_IMAGE.MIME_JPEG : EXPORT_IMAGE.MIME_PNG;
        const url = canvas.toDataURL(mime, EXPORT_IMAGE.JPEG_QUALITY);
        resolve(url.slice(url.indexOf(EXPORT_IMAGE.DATA_URL_BASE64_SEPARATOR) + 1));
      };
      img.src = `${EXPORT_IMAGE.SVG_DATA_URL_PREFIX}${encodeURIComponent(svg)}`;
    });
}

/** Ambiente real do webview: cores resolvidas do tema e rasterização por canvas. */
export function browserExportEnv(doc: Document): ExportEnv {
  return {
    doc,
    cssVar: (name) => doc.defaultView?.getComputedStyle(doc.documentElement).getPropertyValue(name) ?? '',
    rasterize: browserRasterizer(doc),
  };
}
