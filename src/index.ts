/**
 * perry-sqlite: Perry native implementation of Prisma ORM.
 *
 * Drop-in replacement for @prisma/client. Uses sqlx (SQLite) under the hood.
 * The native library reads prisma/schema.prisma at Rust build time (via build.rs)
 * to generate model structs and query dispatchers.
 *
 * Query protocol: JSON objects serialized to strings over FFI.
 * All async operations return Perry Promises.
 */

// FFI declarations
declare function sqlite_connect(configJson: string): Promise<number>;
declare function sqlite_disconnect(handle: number): Promise<void>;
declare function sqlite_execute(handle: number, queryJson: string): Promise<string>;
declare function sqlite_transaction_begin(handle: number): Promise<number>;
declare function sqlite_transaction_end(txHandle: number, optionsJson: string): Promise<void>;

// ─── Model Types (generated from prisma/schema.prisma) ───────────────────────

export interface User {
  id: string;
  email: string;
  passwordHash: string;
  createdAt: Date;
  updatedAt: Date;
  lastActiveAt?: Date | null;
  lastLoginAt?: Date | null;
  deviceTokens?: DeviceToken[];
  watchedWallets?: WatchedWallet[];
  sessions?: Session[];
}

export interface WatchedWallet {
  id: string;
  userId: string;
  address: string;
  label: string;
  ensName?: string | null;
  notes?: string | null;
  isFavorite: boolean;
  createdAt: Date;
  updatedAt: Date;
  notificationsEnabled: boolean;
  notifyChainIds: any;
  notifyAllTx: boolean;
  notifyDexSwaps: boolean;
  notifyNftTransfers: boolean;
  notifyNativeTransfers: boolean;
  notifyTokenTransfers: boolean;
  isIndexed: boolean;
  indexedAt?: Date | null;
  lastSyncBlock?: any | null;
  user?: User;
  sentPushes?: SentPush[];
}

export interface DeviceToken {
  id: string;
  userId: string;
  deviceToken: string;
  deviceType: string;
  deviceName?: string | null;
  apnsEnvironment?: string | null;
  isActive: boolean;
  pushEnabled: boolean;
  createdAt: Date;
  updatedAt: Date;
  user?: User;
}

export interface TokenPrice {
  id: string;
  tokenAddress: string;
  chainId: number;
  usdPrice: number;
  nativePrice?: any | null;
  source?: string | null;
  poolAddress?: string | null;
  confidence?: number | null;
  liquidityUsd?: number | null;
  createdAt: Date;
  updatedAt: Date;
}

export interface NativeCurrencyPrice {
  id: string;
  chainId: number;
  currency: string;
  usdPrice: number;
  createdAt: Date;
  updatedAt: Date;
}

export interface CachedTransaction {
  id: string;
  txHash: string;
  chainId: number;
  blockNumber: bigint;
  blockTimestamp: Date;
  fromAddress: string;
  toAddress?: string | null;
  value: string;
  input: string;
  gas: string;
  gasPrice: string;
  maxFeePerGas?: string | null;
  maxPriorityFee?: string | null;
  nonce: bigint;
  transactionIndex: number;
  type?: number | null;
  status?: number | null;
  gasUsed?: string | null;
  contractAddress?: string | null;
  logs: any;
  createdAt: Date;
}

export interface CachedBlock {
  id: string;
  blockNumber: bigint;
  chainId: number;
  timestamp: Date;
  blockHash: string;
  createdAt: Date;
}

export interface AddressTransactionLink {
  id: string;
  address: string;
  txHash: string;
  chainId: number;
  role: string;
  createdAt: Date;
}

export interface SentPush {
  id: string;
  watchedWalletId: string;
  txHash: string;
  chainId: number;
  transactionType: string;
  title: string;
  body: string;
  payload?: any | null;
  deviceTokensSent: number;
  deviceTokensFailed: number;
  deliveryStatus: string;
  errorMessage?: string | null;
  sentAt: Date;
  watchedWallet?: WatchedWallet;
}

export interface ChainSyncState {
  id: string;
  chainId: number;
  lastProcessedBlock: bigint;
  lastProcessedAt: Date;
}

export interface Session {
  id: string;
  userId: string;
  name: string;
  isDefault: boolean;
  activeTabId?: string | null;
  createdAt: Date;
  lastModified: Date;
  user?: User;
  tabs?: SessionTab[];
  items?: SessionItem[];
  connections?: SessionConnection[];
}

export interface SessionTab {
  id: string;
  sessionId: string;
  type: string;
  title: string;
  itemId?: string | null;
  scrollPosition?: number | null;
  additionalState: any;
  sortOrder: number;
  createdAt: Date;
}

export interface SessionItem {
  id: string;
  sessionId: string;
  type: string;
  title: string;
  subtitle: string;
  data: any;
  createdAt: Date;
  session?: Session;
  tabs?: SessionTab[];
  connectionsAsItemA?: SessionConnection[];
  connectionsAsItemB?: SessionConnection[];
}

export interface SessionConnection {
  id: string;
  sessionId: string;
  itemAId: string;
  itemBId: string;
  connectionType: string;
  notes?: string | null;
  createdAt: Date;
}

export interface IndexedTokenBalance {
  id: string;
  walletAddress: string;
  chainId: number;
  tokenAddress: string;
  balance: string;
  blockNumber: bigint;
  tokenSymbol?: string | null;
  tokenName?: string | null;
  tokenDecimals?: number | null;
  tokenType?: string | null;
  updatedAt: Date;
}

export interface IndexedNativeBalance {
  id: string;
  walletAddress: string;
  chainId: number;
  balance: string;
  blockNumber: bigint;
  updatedAt: Date;
}

export interface ReorgBuffer {
  id: string;
  walletAddress: string;
  chainId: number;
  tokenAddress: string;
  blockNumber: bigint;
  balanceBefore: string;
  balanceAfter: string;
  txHash: string;
  createdAt: Date;
}

export interface TokenDiscoveryQueue {
  id: string;
  walletAddress: string;
  chainId: number;
  status: string;
  attemptCount: number;
  lastAttemptAt?: Date | null;
  completedAt?: Date | null;
  errorMessage?: string | null;
  tokenCount?: number | null;
  createdAt: Date;
  updatedAt: Date;
}

// ─── Common Prisma arg types ──────────────────────────────────────────────────

export type SortOrder = 'asc' | 'desc';

export interface FindManyArgs<T = any> {
  where?: Partial<T> & Record<string, any>;
  select?: Partial<Record<keyof T, boolean>>;
  include?: Record<string, boolean | Record<string, any>>;
  orderBy?: Partial<Record<keyof T, SortOrder>> | Array<Partial<Record<keyof T, SortOrder>>>;
  take?: number;
  skip?: number;
  cursor?: Partial<T>;
  distinct?: (keyof T)[];
}

export interface FindUniqueArgs<T = any> {
  where: Partial<T> & Record<string, any>;
  select?: Partial<Record<keyof T, boolean>>;
  include?: Record<string, boolean | Record<string, any>>;
}

export interface CreateArgs<T = any> {
  data: Omit<Partial<T>, 'id' | 'createdAt' | 'updatedAt'> & Record<string, any>;
  select?: Partial<Record<keyof T, boolean>>;
  include?: Record<string, boolean | Record<string, any>>;
}

export interface UpdateArgs<T = any> {
  where: Partial<T> & Record<string, any>;
  data: Partial<T> & Record<string, any>;
  select?: Partial<Record<keyof T, boolean>>;
  include?: Record<string, boolean | Record<string, any>>;
}

export interface UpsertArgs<T = any> {
  where: Partial<T> & Record<string, any>;
  create: Record<string, any>;
  update: Record<string, any>;
  select?: Partial<Record<keyof T, boolean>>;
  include?: Record<string, boolean | Record<string, any>>;
}

export interface DeleteArgs<T = any> {
  where: Partial<T> & Record<string, any>;
  select?: Partial<Record<keyof T, boolean>>;
}

export interface DeleteManyArgs<T = any> {
  where?: Partial<T> & Record<string, any>;
}

export interface CountArgs<T = any> {
  where?: Partial<T> & Record<string, any>;
  take?: number;
  skip?: number;
}

// ─── ModelClient ──────────────────────────────────────────────────────────────

/** Execute a query against the SQLite native library. */
async function execQuery(handle: number, model: string, operation: string, args: any): Promise<any> {
  const effectiveArgs = (args === null || args === undefined) ? {} : args;
  const queryJson = JSON.stringify({ model, operation, args: effectiveArgs });
  const resultJson = await sqlite_execute(handle, queryJson);
  return JSON.parse(resultJson);
}

/** Find first record, returning null sentinel if not found. */
async function execFindFirst(handle: number, model: string, args: any): Promise<any> {
  const r = await execQuery(handle, model, 'findFirst', args);
  if (r.__notFound) return null;
  return r;
}

/** Find unique record, throwing if not found. */
async function execFindUniqueOrThrow(handle: number, model: string, args: any): Promise<any> {
  const r = await execQuery(handle, model, 'findUnique', args);
  if (r.__notFound) {
    throw new Error('No ' + model + ' record found');
  }
  return r;
}

/** Count records, extracting the count field from the result object. */
async function execCount(handle: number, model: string, args: any): Promise<number> {
  const r = await execQuery(handle, model, 'count', args);
  return r.count;
}

/** Execute raw SQL and return number of affected rows. */
async function execRawExecute(handle: number, sql: string): Promise<number> {
  const queryJson = JSON.stringify({ model: '__raw', operation: 'executeRaw', args: { sql, values: [] } });
  const resultJson = await sqlite_execute(handle, queryJson);
  const r = JSON.parse(resultJson);
  return r.count;
}

/** Execute raw query SQL and return result rows as an array. */
async function execRawQuery(handle: number, sql: string): Promise<any> {
  const queryJson = JSON.stringify({ model: '__raw', operation: 'queryRaw', args: { sql, values: [] } });
  const resultJson = await sqlite_execute(handle, queryJson);
  return JSON.parse(resultJson);
}

class ModelClient<T> {
  private _handle: number;
  private _model: string;

  constructor(handle: number, model: string) {
    this._handle = handle;
    this._model = model;
  }

  async findMany(args?: FindManyArgs<T>): Promise<T[]> {
    return execQuery(this._handle, this._model, 'findMany', args);
  }

  async findFirst(args?: FindManyArgs<T>): Promise<T | null> {
    return execFindFirst(this._handle, this._model, args);
  }

  async findUnique(args: FindUniqueArgs<T>): Promise<T | null> {
    return execFindFirst(this._handle, this._model, args);
  }

  async findUniqueOrThrow(args: FindUniqueArgs<T>): Promise<T> {
    return execFindUniqueOrThrow(this._handle, this._model, args);
  }

  async create(args: CreateArgs<T>): Promise<T> {
    return execQuery(this._handle, this._model, 'create', args);
  }

  async update(args: UpdateArgs<T>): Promise<T> {
    return execQuery(this._handle, this._model, 'update', args);
  }

  async upsert(args: UpsertArgs<T>): Promise<T> {
    return execQuery(this._handle, this._model, 'upsert', args);
  }

  async delete(args: DeleteArgs<T>): Promise<T> {
    return execQuery(this._handle, this._model, 'delete', args);
  }

  async deleteMany(args?: DeleteManyArgs<T>): Promise<{ count: number }> {
    return execQuery(this._handle, this._model, 'deleteMany', args);
  }

  async count(args?: CountArgs<T>): Promise<number> {
    return execCount(this._handle, this._model, args);
  }

  async updateMany(args: { where?: any; data: any }): Promise<{ count: number }> {
    return execQuery(this._handle, this._model, 'updateMany', args);
  }

  async createMany(args: { data: any[]; skipDuplicates?: boolean }): Promise<{ count: number }> {
    return execQuery(this._handle, this._model, 'createMany', args);
  }
}

// ─── PrismaClient ─────────────────────────────────────────────────────────────

export class PrismaClient {
  private handle: number = 0;
  private connected: boolean = false;

  async $connect(): Promise<void> {
    if (this.connected) return;
    const config = JSON.stringify({ url: process.env.DATABASE_URL });
    this.handle = await sqlite_connect(config);
    this.connected = true;
  }

  async $disconnect(): Promise<void> {
    if (!this.connected) return;
    await sqlite_disconnect(this.handle);
    this.connected = false;
    this.handle = 0;
  }

  async $transaction<T>(
    fn: (tx: PrismaClient) => Promise<T>,
    options?: { maxWait?: number; timeout?: number }
  ): Promise<T> {
    const txHandle = await sqlite_transaction_begin(this.handle);
    const txClient = new PrismaClient();
    // Point the transaction client at the transaction handle
    (txClient as any).handle = txHandle;
    (txClient as any).connected = true;

    try {
      const result = await fn(txClient);
      await sqlite_transaction_end(txHandle, JSON.stringify({ commit: true }));
      return result;
    } catch (err) {
      await sqlite_transaction_end(txHandle, JSON.stringify({ commit: false }));
      throw err;
    }
  }

  async $executeRaw(sql: string): Promise<number> {
    return execRawExecute(this.handle, sql);
  }

  async $queryRaw<T = any>(sql: string): Promise<T> {
    return execRawQuery(this.handle, sql);
  }

  // ─── Model accessors ──────────────────────────────────────────────────────

  get user() { return new ModelClient<User>(this.handle, 'User'); }
  get watchedWallet() { return new ModelClient<WatchedWallet>(this.handle, 'WatchedWallet'); }
  get deviceToken() { return new ModelClient<DeviceToken>(this.handle, 'DeviceToken'); }
  get tokenPrice() { return new ModelClient<TokenPrice>(this.handle, 'TokenPrice'); }
  get nativeCurrencyPrice() { return new ModelClient<NativeCurrencyPrice>(this.handle, 'NativeCurrencyPrice'); }
  get cachedTransaction() { return new ModelClient<CachedTransaction>(this.handle, 'CachedTransaction'); }
  get cachedBlock() { return new ModelClient<CachedBlock>(this.handle, 'CachedBlock'); }
  get addressTransactionLink() { return new ModelClient<AddressTransactionLink>(this.handle, 'AddressTransactionLink'); }
  get sentPush() { return new ModelClient<SentPush>(this.handle, 'SentPush'); }
  get chainSyncState() { return new ModelClient<ChainSyncState>(this.handle, 'ChainSyncState'); }
  get session() { return new ModelClient<Session>(this.handle, 'Session'); }
  get sessionTab() { return new ModelClient<SessionTab>(this.handle, 'SessionTab'); }
  get sessionItem() { return new ModelClient<SessionItem>(this.handle, 'SessionItem'); }
  get sessionConnection() { return new ModelClient<SessionConnection>(this.handle, 'SessionConnection'); }
  get indexedTokenBalance() { return new ModelClient<IndexedTokenBalance>(this.handle, 'IndexedTokenBalance'); }
  get indexedNativeBalance() { return new ModelClient<IndexedNativeBalance>(this.handle, 'IndexedNativeBalance'); }
  get reorgBuffer() { return new ModelClient<ReorgBuffer>(this.handle, 'ReorgBuffer'); }
  get tokenDiscoveryQueue() { return new ModelClient<TokenDiscoveryQueue>(this.handle, 'TokenDiscoveryQueue'); }
}
