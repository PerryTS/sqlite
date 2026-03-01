/**
 * Perry compiler configuration for perry-sqlite.
 *
 * Native Rust implementation of Prisma ORM using sqlx + SQLite.
 * Reads prisma/schema.prisma at build time via build.rs to generate
 * model structs and query dispatchers.
 *
 * Set PRISMA_SCHEMA_PATH env var to point to schema.prisma if not
 * at the default location (../../chainblick/api/prisma/schema.prisma).
 */
export default {
  name: 'perry-sqlite',
  version: '1.0.0',
  entry: 'src/index.ts',
  perry: '0.2.162',

  targets: {
    macos: {
      ffi: 'native/',
      arch: ['arm64', 'x86_64'],
      minOs: '13.0',
    },
    linux: {
      ffi: 'native/',
      arch: ['x86_64', 'aarch64'],
    },
    ios: {
      ffi: 'native/',
      arch: ['arm64'],
      minOs: '16.0',
    },
    android: {
      ffi: 'native/',
      arch: ['aarch64', 'x86_64'],
      minNdk: 24,
    },
    windows: {
      ffi: 'native/',
      arch: ['x86_64', 'aarch64'],
    },
  },

  compiler: {
    stripDebug: true,
    lto: true,
    rustEdition: '2021',
  },

  dev: {
    defaultTarget: 'macos',
    hotReload: false,
    ffiDebugLog: false,
  },
};
