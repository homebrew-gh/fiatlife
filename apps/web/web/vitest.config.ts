import { defineConfig } from "vitest/config";

// The people, the server and the made-up household are all in New York.
process.env.TZ = "America/New_York";

export default defineConfig({ test: { include: ["tests/**/*.test.ts"], testTimeout: 30_000, hookTimeout: 30_000 } });
