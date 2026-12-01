export function matchFiles(files: string[], query: string): string[] {
  const terms = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  const ranked = files.flatMap(path => {
    const full = path.toLowerCase();
    const name = full.split("/").at(-1) ?? full;
    if (!terms.every(term => full.includes(term))) return [];
    const score = terms.reduce((sum, term) => sum + (name === term ? 4 : name.startsWith(term) ? 3 : name.includes(term) ? 2 : 1), 0);
    return [{ path, score }];
  });
  return ranked.sort((a, b) => b.score - a.score || a.path.localeCompare(b.path)).map(item => item.path);
}
