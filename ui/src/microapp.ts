// Turn a saved micro app into a complete HTML document for a sandboxed iframe (srcdoc).

import type { MicroAppFormat } from "./types.js";
import { renderMarkdown } from "./markdown.js";

const CDN = {
  babel: "https://unpkg.com/@babel/standalone@7/babel.min.js",
  tailwind: "https://cdn.tailwindcss.com",
  mermaid: "https://cdn.jsdelivr.net/npm/mermaid@11/dist/mermaid.esm.min.mjs",
  esm: "https://esm.sh",
};

/** JSON that is safe to put inside a <script> element. */
const LS = new RegExp(String.fromCharCode(0x2028), "g")
const PS = new RegExp(String.fromCharCode(0x2029), "g")
const scriptJson = (v: unknown) => JSON.stringify(v).replace(/</g, "\\u003c").replace(LS, "\\u2028").replace(PS, "\\u2029")

const BASE_CSS = `
:root{color-scheme:light dark;font-family:system-ui,-apple-system,"Segoe UI",sans-serif}
body{margin:0;padding:16px;line-height:1.5}
.cv-error{white-space:pre-wrap;font:12px/1.4 ui-monospace,monospace;color:#b42318;background:#fef3f2;border:1px solid #fecdca;padding:10px;border-radius:8px;margin:8px 0}
`;

const ERROR_HOOK = `<script>
(function(){function show(m){var d=document.createElement('div');d.className='cv-error';d.textContent=m;(document.body||document.documentElement).appendChild(d);}
window.addEventListener('error',function(e){show('Error: '+(e.message||e));});
window.addEventListener('unhandledrejection',function(e){show('Error: '+((e.reason&&e.reason.message)||e.reason));});
window.__cvShowError=show;})();
</script>`;

function wrap(body: string, head = "", css = ""): string {
  return `<!doctype html><html><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><style>${BASE_CSS}${css}</style>${ERROR_HOOK}${head}</head><body>${body}</body></html>`;
}

function htmlDoc(src: string): string {
  if (/<html[\s>]|<!doctype/i.test(src)) {
    // Full document: add only the error hook.
    return /<head[^>]*>/i.test(src) ? src.replace(/<head([^>]*)>/i, `<head$1>${ERROR_HOOK}`) : src;
  }
  return wrap(src);
}

function reactDoc(src: string): string {
  // Map every bare import to esm.sh, with React shared.
  const specs = new Set<string>();
  for (const m of src.matchAll(/(?:import|export)\s[^'"]*?from\s*['"]([^'"./][^'"]*)['"]|import\s*['"]([^'"./][^'"]*)['"]/g)) specs.add((m[1] ?? m[2])!);
  const imports: Record<string, string> = {
    react: `${CDN.esm}/react@18.3.1`,
    "react/": `${CDN.esm}/react@18.3.1/`,
    "react-dom": `${CDN.esm}/react-dom@18.3.1?external=react`,
    "react-dom/client": `${CDN.esm}/react-dom@18.3.1/client?external=react`,
  };
  for (const s of specs) if (!(s in imports) && !s.startsWith("react/")) imports[s] = `${CDN.esm}/${s}?external=react,react-dom`;

  let code = src.replace(/export\s+default\s+(?=(async\s+)?function|class|\(|[A-Za-z_$])/, "const __CvDefault = ");
  if (!/__CvDefault/.test(code)) {
    // No default export: render the last capitalised component.
    const names = [...code.matchAll(/(?:function|const|class)\s+([A-Z][A-Za-z0-9_]*)/g)].map((m) => m[1]);
    code += `\nconst __CvDefault = ${names.length ? names[names.length - 1] : "() => null"};`;
  }
  code += `\nimport { createRoot as __cvCreateRoot } from "react-dom/client";\nimport { createElement as __cvH } from "react";\n__cvCreateRoot(document.getElementById("root")).render(__cvH(__CvDefault));\n`;

  const head = `<script src="${CDN.tailwind}"></script><script type="importmap">${scriptJson({ imports })}</script><script src="${CDN.babel}"></script>`;
  const body = `<div id="root"></div><script>
(function(){var src=${scriptJson(code)};
try{var out=Babel.transform(src,{filename:'app.tsx',presets:[['react',{runtime:'automatic'}],['typescript',{isTSX:true,allExtensions:true}]]}).code;
var s=document.createElement('script');s.type='module';s.textContent=out;document.body.appendChild(s);}
catch(e){window.__cvShowError('Could not compile the component:\\n'+e.message);}})();
</script>`;
  return wrap(body, head, "body{padding:0}");
}

function mermaidDoc(src: string): string {
  const body = `<pre class="mermaid" id="m"></pre><script type="module">
const src=${scriptJson(src)};document.getElementById('m').textContent=src;
try{const {default:mermaid}=await import(${scriptJson(CDN.mermaid)});
mermaid.initialize({startOnLoad:false,theme:matchMedia('(prefers-color-scheme: dark)').matches?'dark':'default'});
await mermaid.run({nodes:[document.getElementById('m')]});}catch(e){window.__cvShowError('Could not render the diagram: '+e.message);}
</script>`;
  return wrap(body, "", ".mermaid{display:flex;justify-content:center;background:none;border:0}");
}

function markdownDoc(src: string): string {
  return wrap(
    `<article>${renderMarkdown(src)}</article>`,
    "",
    `article{max-width:760px;margin:0 auto}pre{background:rgba(127,127,127,.12);padding:10px;border-radius:8px;overflow:auto}code{font-family:ui-monospace,monospace;font-size:.92em}table{border-collapse:collapse}td,th{border:1px solid rgba(127,127,127,.35);padding:4px 8px}blockquote{margin:0;padding-left:12px;border-left:3px solid rgba(127,127,127,.4)}a{color:#2563eb}`,
  );
}

function jsonDoc(src: string): string {
  let pretty = src;
  try {
    pretty = JSON.stringify(JSON.parse(src), null, 2);
  } catch {
    /* show as is */
  }
  const esc = pretty.replace(/&/g, "&amp;").replace(/</g, "&lt;");
  return wrap(`<pre>${esc}</pre>`, "", "pre{font:12px/1.5 ui-monospace,monospace;white-space:pre-wrap}");
}

function svgDoc(src: string): string {
  return wrap(`<div class="svg">${src}</div>`, "", ".svg{display:flex;justify-content:center}.svg>svg{max-width:100%;height:auto}");
}

export function buildMicroAppDocument(format: MicroAppFormat, content: string): string {
  switch (format) {
    case "html":
      return htmlDoc(content);
    case "react":
      return reactDoc(content);
    case "mermaid":
      return mermaidDoc(content);
    case "markdown":
      return markdownDoc(content);
    case "json":
      return jsonDoc(content);
    case "svg":
      return svgDoc(content);
  }
}

export const FORMAT_MIME: Record<MicroAppFormat, { mime: string; ext: string }> = {
  html: { mime: "text/html", ext: "html" },
  react: { mime: "text/plain", ext: "jsx" },
  svg: { mime: "image/svg+xml", ext: "svg" },
  markdown: { mime: "text/markdown", ext: "md" },
  mermaid: { mime: "text/plain", ext: "mmd" },
  json: { mime: "application/json", ext: "json" },
};
