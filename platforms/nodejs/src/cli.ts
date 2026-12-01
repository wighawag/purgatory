#!/usr/bin/env node
import "named-logs-context";
import { createServer, type Env } from "purgatory-core";
import { serve } from "@hono/node-server";
import { RemoteLibSQL } from "remote-sql-libsql";
import { createClient } from "@libsql/client";
import fs from "node:fs";
import path from "node:path";
import { Command, Option } from "commander";
import { loadEnv } from "ldenv";

const __dirname = import.meta.dirname;

loadEnv({
  defaultEnvFile: path.join(__dirname, "../.env.default"),
});

type NodeJSEnv = Env & {
  DB: string;
};

async function main() {
  const pkg = JSON.parse(
    fs.readFileSync(path.join(__dirname, "../package.json"), "utf-8"),
  );
  const program = new Command();

  program
    .name("purgatory-nodejs")
    .version(pkg.version)
    .usage(`purgatory-nodejs [--port 2000] [--rpc-url <url>]`)
    .description("run purgatory-nodejs as a node process")
    .option("-p, --port <port>", "port to listen on", "2000")
    .option("--db <sqlite.db>", "path to sqlite db file")
    .option("--rpc-url <url>", "RPC URL for the Ethereum node to proxy to")
    .option("--reset-db", "whether to reset the db")
    // For tests: how long a chain identity check is trusted (default 2000).
    .addOption(
      new Option(
        "--chain-recheck-interval-ms <ms>",
        "chain identity recheck interval",
      ).hideHelp(),
    );

  program.parse(process.argv);

  type Options = {
    port?: string;
    rpcUrl?: string;
    resetDb?: boolean;
    db?: string;
    chainRecheckIntervalMs?: string;
  };

  const options: Options = program.opts();
  const port = options.port ? parseInt(options.port) : 2000;

  // CLI arguments override environment variables
  const env: NodeJSEnv = {
    ...(process.env as NodeJSEnv),
    RPC_URL: options.rpcUrl || process.env.RPC_URL || "http://localhost:8545",
  };

  let db = env.DB;
  if (options.db) {
    db = `file:///${path.resolve(options.db)}`;
  }

  const client = createClient({
    url: db,
  });
  const remoteSQL = new RemoteLibSQL(client);

  const app = createServer<NodeJSEnv>({
    getDB: () => remoteSQL,
    getEnv: () => env,
    chainIdentity: options.chainRecheckIntervalMs
      ? { recheckIntervalMs: parseInt(options.chainRecheckIntervalMs) }
      : undefined,
  });

  console.log(`setting up db...`);
  const response = await app.fetch(
    new Request("http://localhost/api/admin/setup-db", {
      method: "POST",
      // headers: {
      //   Authorization: `Basic ${btoa(`admin:${TOKEN_ADMIN}`)}`,
      // },
    }),
  );
  console.log(response.ok);
  console.log(await response.text());

  if (options.resetDb) {
    console.log(`resetting  db...`);
    await app.fetch(
      new Request("http://localhost/api/admin/reset-db", {
        method: "POST",
        // headers: {
        //   Authorization: `Basic ${btoa(`admin:${TOKEN_ADMIN}`)}`,
        // },
      }),
    );
  }

  // The db belongs to one chain: check the upstream's identity (chain id and
  // block 0's hash) now. On a different chain the db is wiped, as --reset-db
  // does. The same check runs again before requests and before forwarding
  // held transactions, so a node replaced while purgatory runs is followed.
  const identityResponse = await app.fetch(
    new Request("http://localhost/api/admin/check-chain-identity", {
      method: "POST",
    }),
  );
  const identityResult = (await identityResponse.json()) as {
    success: boolean;
    identity?: { chainId: number; genesisHash: string };
    error?: string;
  };
  if (identityResult.success && identityResult.identity) {
    console.log(
      `chain identity: ${identityResult.identity.chainId}:${identityResult.identity.genesisHash}`,
    );
  } else {
    console.log(
      `chain identity not checked yet (${identityResult.error}); it will be on the first request`,
    );
  }

  serve({
    fetch: app.fetch,
    port,
  });

  console.log(`Server is running on http://localhost:${port}`);
  console.log(`RPC proxy configured to: ${env.RPC_URL || "(not configured)"}`);
  console.log(`Endpoints:`);
  console.log(`  - POST /rpc - JSON-RPC proxy endpoint`);
  console.log(`  - GET /health - Health check`);
  console.log(`  - GET /health/upstream - Upstream node health check`);
}
main();
