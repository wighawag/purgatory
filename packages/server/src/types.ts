import {Context} from 'hono';
import {Bindings} from 'hono/types';
import {RemoteSQL} from 'remote-sql';
import type {ChainIdentityOptions} from './chain/identity.js';

export type ServerOptions<Env extends Bindings = Bindings> = {
	getDB: (c: Context<{Bindings: Env}>) => RemoteSQL;
	getEnv: (c: Context<{Bindings: Env}>) => Env;
	// How purgatory checks that its db belongs to the upstream's chain (always on).
	chainIdentity?: ChainIdentityOptions;
};
