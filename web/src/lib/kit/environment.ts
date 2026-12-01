export {version} from '$app/environment';

/**
 * SvelteKit's build version, re-exported so the rest of the app can report it
 * without naming the framework.
 *
 * A re-export rather than a wrapper on purpose. There is nothing to adapt, only
 * somewhere for the import to live, and inventing a function around a constant
 * would be indirection pretending to be a seam.
 */
