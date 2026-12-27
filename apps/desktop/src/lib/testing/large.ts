import type { CatalogTable } from "@mirno/contracts";

/**
 * A made-up shop with as many tables as a grown application has. Its foreign keys, names and
 * sizes are invented, and nothing in it comes from a real database.
 */

/** A part of the shop: its main table, and what hangs on that. */
interface Part {
  main: string;
  parts: readonly string[];
  /** Main tables of other parts that it points at. */
  uses?: readonly string[];
  rows: number;
}

const PARTS: readonly Part[] = [
  {
    main: "users",
    parts: ["sessions", "roles", "addresses", "devices", "settings", "logins", "avatars"],
    rows: 84_000,
  },
  {
    main: "orders",
    parts: ["items", "notes", "discounts", "states", "taxes", "gifts", "returns", "refunds"],
    uses: ["users", "products", "payments"],
    rows: 1_300_000,
  },
  {
    main: "products",
    parts: ["images", "prices", "variants", "options", "texts", "tags", "bundles", "files"],
    uses: ["suppliers"],
    rows: 52_000,
  },
  {
    main: "payments",
    parts: ["attempts", "methods", "disputes", "payouts", "fees", "currencies"],
    uses: ["users"],
    rows: 1_100_000,
  },
  {
    main: "shipments",
    parts: ["parcels", "labels", "carriers", "routes", "events", "zones"],
    uses: ["orders", "warehouses"],
    rows: 940_000,
  },
  {
    main: "warehouses",
    parts: ["shelves", "counts", "transfers", "shifts", "scanners"],
    uses: ["products"],
    rows: 310_000,
  },
  {
    main: "suppliers",
    parts: ["contacts", "contracts", "deliveries", "invoices", "ratings"],
    rows: 2_600,
  },
  {
    main: "campaigns",
    parts: ["audiences", "clicks", "opens", "budgets", "goals", "variants", "links"],
    uses: ["users"],
    rows: 7_400_000,
  },
  {
    main: "tickets",
    parts: ["replies", "attachments", "queues", "surveys", "macros", "escalations"],
    uses: ["users", "orders"],
    rows: 230_000,
  },
  {
    main: "reviews",
    parts: ["votes", "photos", "reports", "answers"],
    uses: ["users", "products"],
    rows: 410_000,
  },
  {
    main: "coupons",
    parts: ["codes", "rules", "uses", "groups"],
    uses: ["orders"],
    rows: 18_000,
  },
  {
    main: "articles",
    parts: ["authors", "drafts", "comments", "topics", "translations"],
    uses: ["users"],
    rows: 3_900,
  },
  {
    main: "subscriptions",
    parts: ["plans", "renewals", "pauses", "credits", "usages"],
    uses: ["users", "payments"],
    rows: 61_000,
  },
  {
    main: "stores",
    parts: ["tills", "hours", "employees", "visits", "events"],
    uses: ["warehouses"],
    rows: 27_000,
  },
];
/** Tables without foreign keys that share the start of their names. */
const NAMES_ONLY: readonly { word: string; parts: readonly string[]; rows: number }[] = [
  {
    word: "audit",
    parts: ["accesses", "changes", "exports", "logins", "policies"],
    rows: 12_000_000,
  },
  { word: "import", parts: ["batches", "columns", "errors", "files"], rows: 4_100 },
  { word: "report", parts: ["days", "months", "regions", "weeks"], rows: 36_000 },
];
const ALONE = ["migrations", "feature_flags", "countries", "languages", "job_queue", "holidays"];
/** What the shop keeps of each part, so that it has as many tables as a grown one. */
const KEPT = ["history", "archive"];

const single = (word: string): string => word.replace(/ies$/, "y").replace(/s$/, "");

function table(name: string, pointsAt: readonly string[], rows: number): CatalogTable {
  const column = (label: string, primaryKeyPosition: number | null, databaseType: string) => ({
    name: label,
    databaseType,
    nullable: primaryKeyPosition === null,
    primaryKeyPosition,
    generated: false,
    restricted: false,
    comment: null,
    choices: [],
    columnType: databaseType === "TEXT" ? ("text" as const) : ("int" as const),
    hasDefault: primaryKeyPosition !== null,
  });
  return {
    schema: "shop",
    name,
    kind: "table",
    columns: [
      column("id", 1, "INTEGER"),
      ...pointsAt.map((other) => column(`${single(other)}_id`, null, "INTEGER")),
      column("name", null, "TEXT"),
      column("created_at", null, "TEXT"),
    ],
    // An archive that nobody asks has none.
    indexes: name.endsWith("_archive")
      ? []
      : pointsAt.map((other) => ({
          name: `${name}_${single(other)}`,
          columns: [`${single(other)}_id`],
          unique: false,
        })),
    hasRestrictedColumns: false,
    foreignKeys: pointsAt.map((other) => ({
      columns: [`${single(other)}_id`],
      referencedTable: other,
      referencedColumns: ["id"],
    })),
    triggers: [],
    checks: [],
    approximateRows: rows,
    comment: null,
  };
}

export function largeTables(): CatalogTable[] {
  const connected = PARTS.flatMap(({ main, parts, uses = [], rows }) => {
    const own = parts.map((part) => `${single(main)}_${part}`);
    return [
      table(main, uses, rows),
      ...own.flatMap((name, at) => [
        table(name, [main], Math.round(rows / (at + 2))),
        ...KEPT.map((kept) => table(`${single(name)}_${kept}`, [name], Math.round(rows / 40))),
      ]),
    ];
  });
  const named = NAMES_ONLY.flatMap(({ word, parts, rows }) =>
    parts.map((part, at) => table(`${word}_${part}`, [], Math.round(rows / (at + 1)))),
  );
  return [...connected, ...named, ...ALONE.map((name) => table(name, [], 200))];
}
