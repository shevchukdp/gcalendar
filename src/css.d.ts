/// Side-effect CSS imports (the entry points import `./app.css` for layout).
/// Declared here because TypeScript 6's checker requires an explicit module
/// declaration for side-effect imports of non-JS assets.
declare module '*.css';
