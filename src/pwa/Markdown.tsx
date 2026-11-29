import MarkdownIt from "markdown-it";

// html:false drops raw HTML; markdown-it's default link validation rejects javascript: URLs.
const md = new MarkdownIt({ html: false, linkify: true, breaks: false });
const defaultLink = md.renderer.rules.link_open ?? ((t, i, o, _e, s) => s.renderToken(t, i, o));
md.renderer.rules.link_open = (tokens, i, opts, env, self) => {
  tokens[i].attrSet("target", "_blank");
  tokens[i].attrSet("rel", "noopener noreferrer");
  return defaultLink(tokens, i, opts, env, self);
};

export function Markdown({ text }: { text: string }) {
  if (!text.trim()) return null;
  return <div className="md" dangerouslySetInnerHTML={{ __html: md.render(text) }} />;
}
