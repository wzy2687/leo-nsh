import { Image, type ImageAsset, token } from "nsh";

/** An SVG icon drawn as a template in a theme color. */
export function Icon(props: { src: ImageAsset; size?: number; tone?: "default" | "muted" | "primary" }) {
  const color = () =>
    props.tone === "muted"
      ? token("muted-foreground")
      : props.tone === "primary"
        ? token("primary")
        : token("foreground");
  return <Image src={props.src} style={{ width: props.size ?? 16, height: props.size ?? 16, tintColor: color() }} />;
}
