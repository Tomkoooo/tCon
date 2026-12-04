import { FileIcon } from "../FileIcon";
import { Icon } from "../icons";

/** VS Code-style breadcrumb: path relative to the project root. */
export function Breadcrumb({ path, root, children }: { path: string; root: string; children?: React.ReactNode }) {
  const rel =
    path === root
      ? root.slice(root.lastIndexOf("/") + 1)
      : path.startsWith(root + "/")
        ? path.slice(root.length + 1)
        : path;
  const parts = rel.split("/").filter(Boolean);
  return (
    <div className="ed-header">
      <div className="ed-crumbs" title={path}>
        {parts.map((part, i) => (
          <span key={i} className="ed-crumb">
            {i === parts.length - 1 && <FileIcon name={part} size={14} />}
            <span className={i === parts.length - 1 ? "ed-crumb-last" : undefined}>{part}</span>
            {i < parts.length - 1 && <Icon name="chevronRight" size={12} className="ed-crumb-sep" />}
          </span>
        ))}
      </div>
      <span className="ed-spacer" />
      {children}
    </div>
  );
}
