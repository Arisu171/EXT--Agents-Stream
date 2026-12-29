import { DatabaseType, DATABASES, findTypeOfScheme, UrlKey, URL_KEYS } from './sqlDatabases';

export const MEMORY_DATABASE = ':memory:';

/** Summary: What a database URL says. Values that it does not name are undefined. */
export interface DatabaseUrl {
  type: DatabaseType;
  host?: string;
  port?: string;
  user?: string;
  password?: string;
  database?: string;
}

function decode(value: string): string {
  try {
    return decodeURIComponent(value);
  } catch {
    return value;
  }
}

/** Summary: Reads `key=value` pairs, whose names are looked up in `urlKeys` of `sqlDatabases.json`. */
function parsePairs(text: string, separator: string, convert: (value: string) => string): Partial<Record<UrlKey, string>> {
  const pattern = new RegExp(`([^=${separator}]+)=(\\{[^}]*\\}|"[^"]*"|'[^']*'|[^${separator}]*)`, 'g');
  const result: Partial<Record<UrlKey, string>> = {};

  for (const [, name, value] of text.matchAll(pattern)) {
    const key = (Object.keys(URL_KEYS) as UrlKey[]).find((candidate) => URL_KEYS[candidate].includes(name.trim().toLowerCase()));
    if (key) {
      result[key] ??= convert(value.trim().replace(/^(?:\{(.*)\}|"(.*)"|'(.*)')$/, '$1$2$3'));
    }
  }

  return result;
}

/** Summary: Splits a port from a host, written as `host:port` or `host,port`. */
function splitHost(address: string | undefined): Pick<DatabaseUrl, 'host' | 'port'> {
  const [, host, port] = /^(?:tcp:)?(\[[^\]]*\]|[^:,]*)(?:[:,](.*))?$/i.exec(address ?? '') ?? [];
  return { host: host?.replace(/^\[|\]$/g, '') || undefined, port: port || undefined };
}

/**
 * Summary: Reads the path of a file URL.
 * Notice: As in SQLAlchemy, three slashes start a relative path and four an absolute one. `file:` follows its own
 *         standard, where three slashes start an absolute path.
 */
function parseFile(rest: string, isFileScheme: boolean): string {
  const path = decode(rest.replace(/[?;].*$/, '')).replace(isFileScheme ? /^\/\// : /^\/\/\/?/, '');
  return path.replace(/^\/(?=[a-z]:)/i, '') || MEMORY_DATABASE;
}

function removeEmpty(url: DatabaseUrl): DatabaseUrl {
  return Object.fromEntries(Object.entries(url).filter(([, value]) => value)) as unknown as DatabaseUrl;
}

/**
 * Summary: Reads a database URL in any common notation.
 * Input: `text` is a URL such as `postgresql://user:password@host:5432/name`, with an optional `jdbc:` in front or
 *        driver such as `+psycopg2`, a list of pairs such as `Server=host,1433;Database=name`, or the path of a database file;
 *        `expected` is the type to assume when the text does not name one.
 * Output: Undefined when the type is neither named nor expected.
 * Notice: The last `@` before the path ends the credentials, so an `@` in the password also works without encoding.
 */
export function parseDatabaseUrl(text: string, expected?: DatabaseType): DatabaseUrl | undefined {
  const source = text.trim().replace(/^jdbc:/i, '');
  const [, scheme, rest] = /^([a-z][a-z\d]*)(?:\+[\w-]+)?:(.*)$/is.exec(source) ?? [];
  const named = scheme && findTypeOfScheme(scheme);
  const type = named === 'sqlite' && scheme.toLowerCase() === 'file' && expected ? expected : named || expected;

  if (!type) {
    return undefined;
  }

  if (DATABASES[type].kind === 'file') {
    return { type, database: named ? parseFile(rest, scheme.toLowerCase() === 'file') : source };
  }

  if (!named) {
    if (!source.includes('=')) {
      return undefined;
    }
    const pairs = parsePairs(source, source.includes(';') ? ';' : '\\s', (value) => value);
    return removeEmpty({ type, ...pairs, ...splitHost(pairs.host), ...(pairs.port ? { port: pairs.port } : {}) });
  }

  const [, credentials = '', address = '', path = '', options = ''] =
    /^\/\/(?:([^/?;]*)@)?([^/?;]*)(\/[^?;]*)?(.*)$/s.exec(rest) ?? [];
  const [, user, password] = /^([^:]*)(?::(.*))?$/s.exec(credentials) ?? [];
  const pairs = options.startsWith(';')
    ? parsePairs(options.slice(1), ';', (value) => value)
    : parsePairs(options.slice(1), '&', decode);
  const location = splitHost(decode(address) || pairs.host);

  return removeEmpty({
    type,
    host: location.host,
    port: location.port ?? pairs.port,
    user: decode(user ?? '') || pairs.user,
    password: decode(password ?? '') || pairs.password,
    database: decode(path.slice(1)) || pairs.database,
  });
}
