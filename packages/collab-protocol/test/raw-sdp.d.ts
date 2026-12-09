/** Fixtures de SDP de navegadores importadas como texto bruto (`?raw` do Vite/Vitest). */
declare module '*.sdp?raw' {
  const content: string;
  export default content;
}
