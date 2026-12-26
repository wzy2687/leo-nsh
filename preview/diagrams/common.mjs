// Parse literal specifications only. Some renderers recursively merge options into defaults.
export function specification(source) {
  const spec = JSON.parse(source, (key, value) => {
    if (["__proto__", "constructor", "prototype"].includes(key)) throw Error("无效的配置项");
    return value;
  });
  if (!spec || typeof spec !== "object" || Array.isArray(spec)) throw Error("需要 JSON 对象");
  return spec;
}

// The preview queues one job per worker. Return only the static image, never executable markup.
export function serve(render) {
  self.onmessage = async ({ data }) => {
    try {
      const svg = await render(data);
      if (!svg || !svg.includes("<svg") || svg.length > 8_000_000) throw Error("图表为空或过大");
      self.postMessage({ svg });
    } catch (error) {
      self.postMessage({ error: String(error.message || error).slice(0, 180) });
    }
  };
}
