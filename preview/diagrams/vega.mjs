import { parse, View, Warn } from "vega";
import { compile } from "vega-lite";
import { expressionInterpreter } from "vega-interpreter";
import { serve, specification } from "./common.mjs";

serve(async ({ kind, source, dark }) => {
  let spec = specification(source);
  if (spec.data?.url) throw Error("离线预览请使用 data.values 内联数据");
  const lite = kind === "vega-lite" || spec.$schema?.includes("/vega-lite/");
  if (lite) {
    if (spec.width === "container") spec.width = 680;
    if (spec.height === "container") spec.height = 340;
    spec = compile(spec).spec;
  }
  if (!spec.marks?.length) throw Error("缺少 marks 或 mark");
  if (spec.data?.some(item => item.url)) throw Error("离线预览请使用 data.values 内联数据");
  // Interpret the expression AST without enabling dynamic JavaScript evaluation.
  const runtime = parse(spec, {}, { ast: true });
  const block = async () => { throw Error("禁止外部资源"); };
  const view = new View(runtime, {
    renderer: "none", expr: expressionInterpreter, logLevel: Warn,
    loader: { load: block, sanitize: block },
  });
  try {
    view.background(spec.background || (dark ? "#f6f8fa" : "white"));
    return await view.toSVG();
  } finally {
    view.finalize();
  }
});
