// The module layers of Studio (.claude/rules/studio.md): app > screens >
// features > api > shared. An import goes down only; features and screens never
// import each other; another module reaches a folder only through its index.
const forbid = (name, from, to) => ({ name, severity: "error", from, to });

module.exports = {
  options: {
    tsConfig: { fileName: "tsconfig.json" },
    doNotFollow: { path: "node_modules" },
  },
  forbidden: [
    forbid(
      "shared-knows-nothing",
      { path: "^src/shared/" },
      { path: "^src/(app|screens|features|api)/" },
    ),
    forbid(
      "api-only-shared",
      { path: "^src/api/" },
      { path: "^src/(app|screens|features)/" },
    ),
    forbid(
      "features-not-up",
      { path: "^src/features/" },
      { path: "^src/(app|screens)/" },
    ),
    forbid("screens-not-up", { path: "^src/screens/" }, { path: "^src/app/" }),
    forbid(
      "features-not-sideways",
      { path: "^src/features/([^/]+)/" },
      { path: "^src/features/", pathNot: "^src/features/$1/" },
    ),
    forbid(
      "screens-not-sideways",
      { path: "^src/screens/([^/]+)/" },
      { path: "^src/screens/", pathNot: "^src/screens/$1/" },
    ),
    forbid(
      "features-through-index",
      { path: "^src/(app|screens|api|shared)/" },
      {
        path: "^src/features/[^/]+/",
        pathNot: "^src/features/[^/]+/index\\.tsx?$",
      },
    ),
    forbid(
      "screens-through-index",
      { path: "^src/app/" },
      {
        path: "^src/screens/[^/]+/",
        pathNot: "^src/screens/[^/]+/index\\.tsx?$",
      },
    ),
    forbid(
      "api-through-index",
      { path: "^src/(app|screens|features|shared)/" },
      { path: "^src/api/", pathNot: "^src/api/index\\.tsx?$" },
    ),
    forbid(
      "shared-through-index",
      { path: "^src/(app|screens|features|api)/" },
      {
        path: "^src/shared/(ui|lib)/",
        pathNot: "^src/shared/(ui|lib)/index\\.tsx?$",
      },
    ),
  ],
};
