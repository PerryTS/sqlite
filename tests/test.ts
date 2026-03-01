/**
 * perry-sqlite integration test suite.
 *
 * Tests every CRUD operation, query operator, and transaction path.
 * Run via tests/run.sh, which compiles and executes this file using Perry.
 *
 * DATABASE_URL must be a SQLite URL, e.g.:
 *   sqlite:/tmp/perry_sqlite_test.db
 */

import { PrismaClient } from 'perry-sqlite';

// ── Test harness ─────────────────────────────────────────────────────────────

let passed = 0;
let failed = 0;

function ok(cond: boolean, msg: string): void {
  if (cond) {
    console.log('  PASS: ' + msg);
    passed++;
  } else {
    console.log('  FAIL: ' + msg);
    failed++;
  }
}

function eq(actual: any, expected: any, msg: string): void {
  const a = JSON.stringify(actual);
  const e = JSON.stringify(expected);
  ok(a === e, msg + ' — got: ' + a + ', want: ' + e);
}

/** Returns true if x is null. Uses JSON.stringify since Perry's !null = false.
 * Note: must store JSON.stringify result in a variable first — Perry's codegen
 * may misclassify JSON.stringify(x) as an object expression in inline position. */
function isNull(x: any): boolean {
  const s = JSON.stringify(x);
  return s === 'null';
}

// ── Table setup ──────────────────────────────────────────────────────────────

async function setupTables(prisma: PrismaClient): Promise<void> {
  console.log('[setup] dropping NativeCurrencyPrice...');
  await prisma.$executeRaw('DROP TABLE IF EXISTS "NativeCurrencyPrice"');
  console.log('[setup] dropping User...');
  await prisma.$executeRaw('DROP TABLE IF EXISTS "User"');
  console.log('[setup] drops done');

  // User: scalar fields from the Prisma schema (relations excluded)
  await prisma.$executeRaw(
    'CREATE TABLE "User" (' +
    '"id" TEXT NOT NULL PRIMARY KEY,' +
    '"email" TEXT NOT NULL,' +
    '"passwordHash" TEXT NOT NULL,' +
    '"createdAt" TEXT NOT NULL,' +
    '"updatedAt" TEXT NOT NULL,' +
    '"lastActiveAt" TEXT,' +
    '"lastLoginAt" TEXT' +
    ')'
  );

  // NativeCurrencyPrice: id, chainId, currency, usdPrice, createdAt, updatedAt
  await prisma.$executeRaw(
    'CREATE TABLE "NativeCurrencyPrice" (' +
    '"id" TEXT NOT NULL PRIMARY KEY,' +
    '"chainId" INTEGER NOT NULL,' +
    '"currency" TEXT NOT NULL,' +
    '"usdPrice" REAL NOT NULL,' +
    '"createdAt" TEXT NOT NULL,' +
    '"updatedAt" TEXT NOT NULL' +
    ')'
  );
}

// ── Main ─────────────────────────────────────────────────────────────────────

async function main(): Promise<void> {
  console.log('[test] starting...');
  const prisma = new PrismaClient();
  console.log('[test] connecting (DATABASE_URL=' + process.env.DATABASE_URL + ')');
  try {
    await prisma.$connect();
  } catch (e) {
    console.log('[test] $connect() threw — likely a bad DATABASE_URL or sqlite_connect error');
    throw e;
  }
  const dbHandle = (prisma as any).handle;
  console.log('[test] connected, handle=' + dbHandle + ' type=' + typeof dbHandle);

  console.log('[test] setting up tables...');
  await setupTables(prisma);
  console.log('[test] tables ready');

  // Stable ISO timestamp for all inserts (avoids non-deterministic Date.now() drift)
  const now = '2025-01-15T10:00:00.000Z';

  // ── 1. create ────────────────────────────────────────────────────────────────
  console.log('\n[1] create');
  const u1 = await prisma.user.create({
    data: {
      id: 'u1',
      email: 'alice@test.com',
      passwordHash: 'hash-alice',
      createdAt: now,
      updatedAt: now,
    },
  });
  console.log('[1] create returned, typeof u1=' + typeof u1);
  console.log('[1] u1 is null=' + (u1 === null) + ' is undefined=' + (u1 === undefined));
  ok(u1.id === 'u1', 'create: id');
  ok(u1.email === 'alice@test.com', 'create: email');
  ok(u1.passwordHash === 'hash-alice', 'create: passwordHash');
  ok(isNull(u1.lastActiveAt), 'create: nullable field is null');

  // ── 2. findMany (bare) ───────────────────────────────────────────────────────
  console.log('\n[2] findMany');
  await prisma.user.create({ data: { id: 'u2', email: 'bob@test.com', passwordHash: 'hash-bob', createdAt: now, updatedAt: now } });
  await prisma.user.create({ data: { id: 'u3', email: 'carol@test.com', passwordHash: 'hash-carol', createdAt: now, updatedAt: now } });

  const allUsers = await prisma.user.findMany();
  eq(allUsers.length, 3, 'findMany: 3 records');

  // ── 3. findMany with equality where ──────────────────────────────────────────
  console.log('\n[3] where — equality');
  const aliceOnly = await prisma.user.findMany({ where: { email: 'alice@test.com' } });
  eq(aliceOnly.length, 1, 'where eq: 1 result');
  ok(aliceOnly[0].id === 'u1', 'where eq: correct record');

  // ── 4. where — string operators ──────────────────────────────────────────────
  console.log('\n[4] where — string operators');

  const containsAll = await prisma.user.findMany({ where: { email: { contains: 'test.com' } } });
  eq(containsAll.length, 3, 'contains: all match test.com');

  const startsAlice = await prisma.user.findMany({ where: { email: { startsWith: 'alice' } } });
  eq(startsAlice.length, 1, 'startsWith alice: 1 result');

  const endsBob = await prisma.user.findMany({ where: { email: { endsWith: 'bob@test.com' } } });
  eq(endsBob.length, 1, 'endsWith bob@test.com: 1 result');

  // ── 5. where — in / notIn ────────────────────────────────────────────────────
  console.log('\n[5] where — in / notIn');

  const inTwo = await prisma.user.findMany({ where: { id: { in: ['u1', 'u3'] } } });
  eq(inTwo.length, 2, 'in [u1,u3]: 2 results');

  const notInTwo = await prisma.user.findMany({ where: { id: { notIn: ['u1', 'u3'] } } });
  eq(notInTwo.length, 1, 'notIn [u1,u3]: 1 result');
  ok(notInTwo[0].id === 'u2', 'notIn: remaining is u2');

  const emptyIn = await prisma.user.findMany({ where: { id: { in: [] } } });
  eq(emptyIn.length, 0, 'in []: 0 results');

  // ── 6. where — AND / OR / NOT ────────────────────────────────────────────────
  console.log('\n[6] where — AND / OR / NOT');

  const andResult = await prisma.user.findMany({
    where: { AND: [{ email: 'alice@test.com' }, { passwordHash: 'hash-alice' }] },
  });
  eq(andResult.length, 1, 'AND: 1 match');

  const orResult = await prisma.user.findMany({
    where: { OR: [{ email: 'alice@test.com' }, { email: 'bob@test.com' }] },
  });
  eq(orResult.length, 2, 'OR: 2 matches');

  const notResult = await prisma.user.findMany({
    where: { NOT: { email: 'alice@test.com' } },
  });
  eq(notResult.length, 2, 'NOT: excludes alice');

  // ── 7. orderBy ───────────────────────────────────────────────────────────────
  console.log('\n[7] orderBy');

  const asc = await prisma.user.findMany({ orderBy: { email: 'asc' } });
  ok(asc[0].email === 'alice@test.com', 'orderBy asc: first is alice');
  ok(asc[2].email === 'carol@test.com', 'orderBy asc: last is carol');

  const desc = await prisma.user.findMany({ orderBy: { email: 'desc' } });
  ok(desc[0].email === 'carol@test.com', 'orderBy desc: first is carol');

  // ── 8. take / skip ────────────────────────────────────────────────────────────
  console.log('\n[8] take / skip');

  const page1 = await prisma.user.findMany({ orderBy: { email: 'asc' }, take: 2 });
  eq(page1.length, 2, 'take 2: 2 records');
  ok(page1[0].email === 'alice@test.com', 'take 2: starts at alice');

  const page2 = await prisma.user.findMany({ orderBy: { email: 'asc' }, take: 2, skip: 1 });
  eq(page2.length, 2, 'take 2 skip 1: 2 records');
  ok(page2[0].email === 'bob@test.com', 'take 2 skip 1: starts at bob');

  const skipOnly = await prisma.user.findMany({ orderBy: { email: 'asc' }, skip: 2 });
  eq(skipOnly.length, 1, 'skip 2: 1 record');
  ok(skipOnly[0].email === 'carol@test.com', 'skip 2: carol only');

  // ── 9. findFirst ─────────────────────────────────────────────────────────────
  console.log('\n[9] findFirst');

  const firstBob = await prisma.user.findFirst({ where: { email: 'bob@test.com' } });
  ok(firstBob !== null, 'findFirst: found bob');
  ok(firstBob !== null && firstBob.id === 'u2', 'findFirst: correct id');

  const firstNone = await prisma.user.findFirst({ where: { email: 'nobody@test.com' } });
  ok(isNull(firstNone), 'findFirst: null when not found');

  // ── 10. findUnique ───────────────────────────────────────────────────────────
  console.log('\n[10] findUnique');

  const uniqueAlice = await prisma.user.findUnique({ where: { id: 'u1' } });
  ok(uniqueAlice !== null, 'findUnique: found alice');
  ok(uniqueAlice !== null && uniqueAlice.email === 'alice@test.com', 'findUnique: correct email');

  const uniqueMiss = await prisma.user.findUnique({ where: { id: 'nonexistent' } });
  ok(isNull(uniqueMiss), 'findUnique: null for missing id');

  // ── 11. count ────────────────────────────────────────────────────────────────
  console.log('\n[11] count');

  const total = await prisma.user.count();
  eq(total, 3, 'count: 3 total');

  const aliceCount = await prisma.user.count({ where: { id: 'u1' } });
  eq(aliceCount, 1, 'count with where: 1');

  const containsCount = await prisma.user.count({ where: { email: { contains: 'test.com' } } });
  eq(containsCount, 3, 'count contains: 3');

  // ── 12. update ───────────────────────────────────────────────────────────────
  console.log('\n[12] update');

  const updated = await prisma.user.update({
    where: { id: 'u1' },
    data: { passwordHash: 'new-hash-alice' },
  });
  ok(updated.id === 'u1', 'update: returns id');
  ok(updated.passwordHash === 'new-hash-alice', 'update: field changed');

  const verify = await prisma.user.findUnique({ where: { id: 'u1' } });
  ok(verify !== null && verify.passwordHash === 'new-hash-alice', 'update: persisted');

  // ── 13. updateMany ───────────────────────────────────────────────────────────
  console.log('\n[13] updateMany');

  // Give bob and carol a shared hash to batch-update
  await prisma.user.update({ where: { id: 'u2' }, data: { passwordHash: 'batch-target' } });
  await prisma.user.update({ where: { id: 'u3' }, data: { passwordHash: 'batch-target' } });

  const batchResult = await prisma.user.updateMany({
    where: { passwordHash: 'batch-target' },
    data: { passwordHash: 'batch-updated' },
  });
  eq(batchResult.count, 2, 'updateMany: count 2');

  const batchVerify = await prisma.user.count({ where: { passwordHash: 'batch-updated' } });
  eq(batchVerify, 2, 'updateMany: 2 have new hash');

  // ── 14. upsert — create path ─────────────────────────────────────────────────
  console.log('\n[14] upsert — create');

  const ncp1 = await prisma.nativeCurrencyPrice.upsert({
    where: { id: 'ncp-eth' },
    create: { id: 'ncp-eth', chainId: 1, currency: 'ETH', usdPrice: 3000.0, createdAt: now, updatedAt: now },
    update: { usdPrice: 3000.0 },
  });
  ok(ncp1.id === 'ncp-eth', 'upsert create: id');
  ok(ncp1.currency === 'ETH', 'upsert create: currency');

  const ncpCount = await prisma.nativeCurrencyPrice.count();
  eq(ncpCount, 1, 'upsert create: 1 record created');

  // ── 15. upsert — update path ─────────────────────────────────────────────────
  console.log('\n[15] upsert — update');

  const ncp1Up = await prisma.nativeCurrencyPrice.upsert({
    where: { id: 'ncp-eth' },
    create: { id: 'ncp-eth', chainId: 1, currency: 'ETH', usdPrice: 9999.0, createdAt: now, updatedAt: now },
    update: { usdPrice: 3500.0 },
  });
  ok(ncp1Up.id === 'ncp-eth', 'upsert update: id');
  // usdPrice should be 3500 (from update), not 9999 (from create)
  ok(ncp1Up.usdPrice === 3500, 'upsert update: usdPrice is 3500');

  const ncpCountAfter = await prisma.nativeCurrencyPrice.count();
  eq(ncpCountAfter, 1, 'upsert update: no duplicate created');

  // ── 16. delete ───────────────────────────────────────────────────────────────
  console.log('\n[16] delete');

  const deleted = await prisma.user.delete({ where: { id: 'u3' } });
  ok(deleted.id === 'u3', 'delete: returns deleted record');
  ok(deleted.email === 'carol@test.com', 'delete: correct email');

  const countAfterDel = await prisma.user.count();
  eq(countAfterDel, 2, 'delete: count decremented');

  const deletedLookup = await prisma.user.findUnique({ where: { id: 'u3' } });
  ok(isNull(deletedLookup), 'delete: record gone');

  // ── 17. deleteMany ───────────────────────────────────────────────────────────
  console.log('\n[17] deleteMany');

  await prisma.user.create({ data: { id: 'tmp1', email: 'tmp1@test.com', passwordHash: 'tmp', createdAt: now, updatedAt: now } });
  await prisma.user.create({ data: { id: 'tmp2', email: 'tmp2@test.com', passwordHash: 'tmp', createdAt: now, updatedAt: now } });

  const delManyRes = await prisma.user.deleteMany({ where: { passwordHash: 'tmp' } });
  eq(delManyRes.count, 2, 'deleteMany: count 2');

  const afterDelMany = await prisma.user.count();
  eq(afterDelMany, 2, 'deleteMany: 2 remain (u1 and u2)');

  // ── 18. createMany ───────────────────────────────────────────────────────────
  console.log('\n[18] createMany');

  const manyRes = await prisma.user.createMany({
    data: [
      { id: 'm1', email: 'm1@test.com', passwordHash: 'many', createdAt: now, updatedAt: now },
      { id: 'm2', email: 'm2@test.com', passwordHash: 'many', createdAt: now, updatedAt: now },
      { id: 'm3', email: 'm3@test.com', passwordHash: 'many', createdAt: now, updatedAt: now },
    ],
  });
  eq(manyRes.count, 3, 'createMany: inserted 3');

  const afterCreateMany = await prisma.user.count();
  eq(afterCreateMany, 5, 'createMany: total 5');

  // ── 19. createMany — skipDuplicates ──────────────────────────────────────────
  console.log('\n[19] createMany skipDuplicates');

  const skipRes = await prisma.user.createMany({
    data: [
      { id: 'm1', email: 'm1@test.com', passwordHash: 'many', createdAt: now, updatedAt: now }, // duplicate
      { id: 'm4', email: 'm4@test.com', passwordHash: 'many', createdAt: now, updatedAt: now }, // new
    ],
    skipDuplicates: true,
  });
  // m4 is inserted, m1 is skipped
  ok(skipRes.count >= 1, 'createMany skipDuplicates: at least 1 inserted');

  const afterSkip = await prisma.user.count();
  eq(afterSkip, 6, 'createMany skipDuplicates: 1 new record added');

  // ── 20. $transaction — commit ────────────────────────────────────────────────
  console.log('\n[20] $transaction commit');

  await prisma.$transaction(async (tx) => {
    await tx.user.create({
      data: { id: 'tx1', email: 'tx1@test.com', passwordHash: 'txhash', createdAt: now, updatedAt: now },
    });
    const inTx = await tx.user.findUnique({ where: { id: 'tx1' } });
    ok(inTx !== null, 'transaction: record visible inside tx');
  });

  const afterCommit = await prisma.user.findUnique({ where: { id: 'tx1' } });
  ok(afterCommit !== null, 'transaction commit: record persists');

  // ── 21. $transaction — rollback ──────────────────────────────────────────────
  console.log('\n[21] $transaction rollback');

  let caughtError = false;
  try {
    await prisma.$transaction(async (tx) => {
      await tx.user.create({
        data: { id: 'rb1', email: 'rb1@test.com', passwordHash: 'rbhash', createdAt: now, updatedAt: now },
      });
      throw new Error('deliberate rollback');
    });
  } catch (e) {
    caughtError = true;
  }
  ok(caughtError, 'transaction rollback: error propagated');

  const afterRollback = await prisma.user.findUnique({ where: { id: 'rb1' } });
  ok(isNull(afterRollback), 'transaction rollback: record not persisted');

  // ── 22. $queryRaw ────────────────────────────────────────────────────────────
  console.log('\n[22] $queryRaw');

  // Note: queryRaw returns all column values as strings (see execute_raw in lib.rs)
  const rawRows = await prisma.$queryRaw('SELECT COUNT(*) as cnt FROM "User"');
  ok(Array.isArray(rawRows), '$queryRaw: returns array');
  eq(rawRows.length, 1, '$queryRaw: 1 row');
  ok(rawRows[0].cnt !== undefined, '$queryRaw: cnt field present');

  // ── 23. $executeRaw — returns affected rows ───────────────────────────────────
  console.log('\n[23] $executeRaw');

  const affected = await prisma.$executeRaw(
    'UPDATE "User" SET "passwordHash" = \'exec-raw\' WHERE "id" = \'u1\''
  );
  ok(typeof affected === 'number', '$executeRaw: returns number');
  eq(affected, 1, '$executeRaw: 1 row affected');

  const execVerify = await prisma.user.findUnique({ where: { id: 'u1' } });
  ok(execVerify !== null && execVerify.passwordHash === 'exec-raw', '$executeRaw: change persisted');

  // ── 24. isNull / isNotNull ────────────────────────────────────────────────────
  console.log('\n[24] isNull / isNotNull');

  // Set lastActiveAt on u1 only
  await prisma.user.update({ where: { id: 'u1' }, data: { lastActiveAt: now } });

  const nullActives = await prisma.user.findMany({ where: { lastActiveAt: { isNull: true } } });
  ok(nullActives.length > 0, 'isNull: found records with null lastActiveAt');
  // u1 should NOT be in the null-lastActiveAt list — count matches instead of !bool (Perry !true bug)
  let u1InNullCount = 0;
  for (let i = 0; i < nullActives.length; i++) {
    if (nullActives[i].id === 'u1') {
      u1InNullCount++;
    }
  }
  ok(u1InNullCount === 0, 'isNull: u1 excluded (has lastActiveAt set)');

  const notNullActives = await prisma.user.findMany({ where: { lastActiveAt: { isNotNull: true } } });
  eq(notNullActives.length, 1, 'isNotNull: only u1 has lastActiveAt');
  ok(notNullActives.length >= 1 && notNullActives[0].id === 'u1', 'isNotNull: correct record');

  // ── 25. select — partial column projection ────────────────────────────────────
  console.log('\n[25] select');

  const partial = await prisma.user.findUnique({
    where: { id: 'u1' },
    select: { id: true, email: true },
  });
  ok(partial !== null, 'select: record found');
  ok(partial !== null && partial.id === 'u1', 'select: id present');
  ok(partial !== null && partial.email === 'alice@test.com', 'select: email present');

  // ── 26. gt / gte / lt / lte on integers ──────────────────────────────────────
  console.log('\n[26] numeric operators (gt/gte/lt/lte)');

  // Add more NativeCurrencyPrice rows for numeric filter tests
  await prisma.nativeCurrencyPrice.create({ data: { id: 'ncp-bnb', chainId: 56, currency: 'BNB', usdPrice: 400.0, createdAt: now, updatedAt: now } });
  await prisma.nativeCurrencyPrice.create({ data: { id: 'ncp-matic', chainId: 137, currency: 'MATIC', usdPrice: 1.5, createdAt: now, updatedAt: now } });

  const gtResult = await prisma.nativeCurrencyPrice.findMany({ where: { chainId: { gt: 1 } } });
  ok(gtResult.length >= 2, 'gt: chains > 1 (bnb and matic)');

  const lteResult = await prisma.nativeCurrencyPrice.findMany({ where: { chainId: { lte: 56 } } });
  ok(lteResult.length >= 2, 'lte: chains <= 56 (eth and bnb)');

  const gteResult = await prisma.nativeCurrencyPrice.findMany({ where: { chainId: { gte: 137 } } });
  eq(gteResult.length, 1, 'gte: chainId >= 137 → only matic');
  ok(gteResult.length >= 1 && gteResult[0].currency === 'MATIC', 'gte: correct record');

  const ltResult = await prisma.nativeCurrencyPrice.findMany({ where: { chainId: { lt: 100 } } });
  eq(ltResult.length, 2, 'lt: chainId < 100 → eth and bnb');

  // ── Cleanup ───────────────────────────────────────────────────────────────────
  await prisma.$disconnect();

  // ── Summary ───────────────────────────────────────────────────────────────────
  console.log('\n' + '='.repeat(60));
  console.log('Results: ' + passed + ' passed, ' + failed + ' failed');

  if (failed > 0) {
    throw new Error(failed.toString() + ' test(s) failed — see FAIL lines above');
  }

  console.log('All tests passed!');
}

main().catch(err => {
  console.log('[test] uncaught error: ' + err);
});
