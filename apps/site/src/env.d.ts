/** Written into the pages by vite.config.ts from config/site.json and config/defaults.json. */
declare const __SITE__: {
  address: string;
  repository: { url: string; branch: string; public: boolean };
  download: {
    version: string;
    page: string;
    mac: string;
    windows: string;
    macSystem: string;
  } | null;
};
