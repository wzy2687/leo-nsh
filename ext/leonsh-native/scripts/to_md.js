// @output script_args[0]
// Copy this script to the body of @command to_md under @settings to customize it.
if (hook && hook.ok === false) return
if (script_args.length !== 1) throw Error('Expected to_md("./abook.md")')

const parts = ["---\ntitle: " + JSON.stringify(p.h) + "\n---\n\n"]

function render(node, depth) {
    if (depth > 0) {
        // A section belongs at its reference, never in the table of contents.
        if (node.isSectionDefinition()) return
        const title = node.h
        if (title !== "!Declarations" && !/^placeholder level \d+/.test(title)) {
            parts.push("#".repeat(Math.min(depth, 6)) + " " + title.trim() + "\n")
        }
    }
    parts.push(node.expandedBody())
    for (const child of node.children()) render(child, depth + 1)
}

render(p, 0)
const changed = g.writeOutput(parts.join(""))
g.es(changed ? "Markdown exported:" : "Markdown unchanged:", script_output)
