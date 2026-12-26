import { init } from "echarts";
import { serve, specification } from "./common.mjs";

serve(({ source, dark }) => {
  const options = specification(source);
  if (!options.series && !options.baseOption && !options.graphic) throw Error("缺少 series");
  const chart = init(null, dark ? "dark" : null, {
    renderer: "svg", ssr: true, width: 800, height: 400,
  });
  try {
    chart.setOption({ ...options, animation: false, silent: true });
    return chart.renderToSVGString();
  } finally {
    chart.dispose();
  }
});
