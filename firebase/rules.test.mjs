// Proves what database.rules.json allows and refuses, against the emulators:
//
//   npx firebase-tools emulators:exec --project demo-spotimir \
//     --only auth,database "node rules.test.mjs"
//
// Plain fetch, nothing to install.

const DB = `http://${process.env.FIREBASE_DATABASE_EMULATOR_HOST ?? '127.0.0.1:9000'}`;
const AUTH = `http://${process.env.FIREBASE_AUTH_EMULATOR_HOST ?? '127.0.0.1:9099'}`;
const NS = `${process.env.GCLOUD_PROJECT ?? 'demo-spotimir'}-default-rtdb`;
const NOW = { '.sv': 'timestamp' };
const DAY = 86_400_000;

let passed = 0;
let failed = 0;

function check(name, ok, got) {
  if (ok) {
    passed += 1;
  } else {
    failed += 1;
    console.log(`FAILED  ${name}  (${got})`);
  }
}

async function signUp() {
  const answer = await fetch(
    `${AUTH}/identitytoolkit.googleapis.com/v1/accounts:signUp?key=demo`,
    {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ returnSecureToken: true }),
    },
  );
  const { localId, idToken } = await answer.json();
  return { uid: localId, token: idToken };
}

/** `who` is a signed-in user, `null` for nobody, `'admin'` to skip the rules. */
async function call(who, method, path, body) {
  const url = new URL(`${DB}/${path}.json`);
  url.searchParams.set('ns', NS);
  const headers = {};
  if (who === 'admin') headers.Authorization = 'Bearer owner';
  else if (who) url.searchParams.set('auth', who.token);
  const answer = await fetch(url, {
    method,
    headers,
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  return { status: answer.status, body: await answer.json().catch(() => null) };
}

async function allowed(name, ...request) {
  const { status, body } = await call(...request);
  check(`allowed: ${name}`, status === 200, `${status} ${JSON.stringify(body)}`);
  return body;
}

async function refused(name, ...request) {
  const { status, body } = await call(...request);
  // Only a rule may refuse; a malformed request (400) proves nothing.
  check(`refused: ${name}`, status === 401, `${status} ${JSON.stringify(body)}`);
}

async function admin(path, value) {
  const { status } = await call('admin', 'PUT', path, value);
  if (status !== 200) throw new Error(`the emulator refused the admin: ${path} ${status}`);
}

const ALPHABET = '23456789ABCDEFGHJKMNPQRSTVWXYZ';
const random = (letters, count) =>
  Array.from({ length: count }, () => letters[Math.floor(Math.random() * letters.length)]).join('');
const newCode = () => random(ALPHABET, 8);
const slot = (who, number = 0) => `${who.uid}_${String(number).padStart(2, '0')}`;
const newBeacon = () => random('0123456789abcdef', 32);

const song = (more = {}) => ({
  uri: 'spotify:track:4uLU6hMCjMI75M1A2tKUQC',
  title: 'Título "one"',
  artists: 'Someone',
  art: 'https://i.scdn.co/image/ab67616d00001e02',
  ms: 213_000,
  ...more,
});
const person = (name) => ({ name, joined: NOW, seen: NOW });
const playBy = (who, more = {}) => ({
  song: song(),
  position_ms: 1000,
  at: Date.now(),
  playing: true,
  by: who.uid,
  serial: 1,
  ...more,
});
const queuedBy = (who, more = {}) => ({ song: song(), by: who.uid, at: NOW, ...more });
const reactionBy = (who, more = {}) => ({ emoji: '🔥', by: who.uid, at: NOW, ...more });
const RULES = { guests_add: true, guests_control: false, vote_skip: true, locked: false };
const newJam = (host, rules = RULES) => ({
  meta: { host: host.uid, created: NOW, rules },
  members: { [host.uid]: person('Host') },
});

/** A jam and the pointer that says it is its host's only one, as one write. */
const creation = (code, jam, who) => ({ [`jams/${code}`]: jam, [`hosts/${who.uid}`]: code });
/** Ends the jam `who` may still host, so the next can be made. */
async function free(who) {
  const { body } = await call('admin', 'GET', `hosts/${who.uid}`);
  if (body) await admin(`jams/${body}`, null);
}

const [host, guest, friend, stranger] = await Promise.all([1, 2, 3, 4].map(signUp));

/** A fresh jam with `host`, `guest` and `friend` in it. */
async function jam(rules = RULES) {
  const code = newCode();
  await free(host);
  await allowed('create a jam', host, 'PATCH', '', creation(code, newJam(host, rules), host));
  for (const who of [guest, friend]) {
    await allowed('join', who, 'PUT', `jams/${code}/members/${who.uid}`, person('Guest'));
  }
  return code;
}
const age = (code, who, ms) => admin(`jams/${code}/members/${who.uid}/seen`, Date.now() - ms);

// Nothing by default.
for (const path of ['', 'jams', 'along', 'listening', 'hosts', 'clock', 'friends', 'blocked', 'inbox', 'presence', 'friend_codes', 'friend_code_of', 'other']) {
  await refused(`reading /${path}`, stranger, 'GET', path);
  await refused(`writing /${path}`, stranger, 'PUT', path || 'x', { a: 1 });
}
await refused('listing jams by key', stranger, 'GET', 'jams');

// Creating.
{
  const code = newCode();
  const make = (name, jam, who = host, under = code) =>
    refused(`create ${name}`, who, 'PATCH', '', creation(under, jam, who ?? host));
  await make('without signing in', newJam(host), null);
  await make('for someone else', newJam(host), guest);
  await make('without meta', { members: { [host.uid]: person('A') } });
  await make('with another member', {
    ...newJam(host),
    members: { [host.uid]: person('A'), [guest.uid]: person('B') },
  });
  await make('without being a member', { meta: newJam(host).meta });
  await make('with an unknown child', { ...newJam(host), extra: 1 });
  await make('with someone banned', { ...newJam(host), banned: { [guest.uid]: true } });
  await make('with a queue', { ...newJam(host), queue: { [slot(host)]: queuedBy(host) } });
  await make('under a short code', newJam(host), host, 'ABC');
  await make('under look-alikes', newJam(host), host, 'ABCD0OIL');
  await make('with an old time', { ...newJam(host), meta: { ...newJam(host).meta, created: 5 } });
  await make('with bad rules', newJam(host, { ...RULES, x: true }));
  await make('with half the rules', newJam(host, { guests_add: true }));
  await refused('create without saying whose', host, 'PUT', `jams/${code}`, newJam(host));
  await refused('claiming to host nothing', host, 'PUT', `hosts/${host.uid}`, code);
  const second = newCode();
  await refused('create two at once', host, 'PATCH', '', {
    ...creation(code, newJam(host), host),
    [`jams/${second}`]: newJam(host),
  });
  await allowed('create', host, 'PATCH', '', creation(code, newJam(host), host));
  await make('over a jam', newJam(guest), guest);
  await make('over your own jam', newJam(host));
  await make('a second jam', newJam(host), host, second);
  await refused("forgetting the first jam to make a second", host, 'PATCH', '', {
    [`jams/${second}`]: newJam(host),
    [`hosts/${host.uid}`]: null,
  });
  await refused("reading another's pointer", guest, 'GET', `hosts/${host.uid}`);
  await refused("claiming another's jam", guest, 'PUT', `hosts/${guest.uid}`, code);
  await allowed('reading your pointer', host, 'GET', `hosts/${host.uid}`);
  await allowed('ending the first', host, 'DELETE', `jams/${code}`);
  await allowed('create another after it', host, 'PATCH', '', creation(second, newJam(host), host));
}

// Abandoned jams.
{
  const code = await jam();
  const path = `jams/${code}`;
  await age(code, host, DAY - 60_000);
  await refused('a stranger removing a jam left for less than a day', stranger, 'DELETE', path);
  await refused('replacing a jam left for less than a day', stranger, 'PATCH', '', creation(code, newJam(stranger), stranger));
  await age(code, host, DAY + 60_000);
  await admin(`${path}/queue/${slot(guest)}`, { ...queuedBy(guest), at: 1 });
  await refused('signed out, removing an abandoned jam', null, 'DELETE', path);
  await refused('reading an abandoned jam', stranger, 'GET', path);
  await refused('moving into an abandoned jam to read it', stranger, 'PATCH', '', {
    [`${path}/meta/host`]: stranger.uid,
    [`${path}/meta/created`]: NOW,
    [`${path}/members/${stranger.uid}`]: person('S'),
    [`hosts/${stranger.uid}`]: code,
  });
  await allowed('replacing an abandoned jam', stranger, 'PATCH', '', creation(code, newJam(stranger), stranger));
  const left = await jam();
  await age(left, host, DAY + 60_000);
  await allowed('anyone removing an abandoned jam', friend, 'DELETE', `jams/${left}`);
}

// Reading.
{
  const code = await jam();
  const path = `jams/${code}`;
  await allowed('a member reading', guest, 'GET', path);
  await refused('reading with only the code', stranger, 'GET', path);
  await refused('reading without signing in', null, 'GET', path);
  for (const place of ['members', 'queue', 'play', 'banned', 'meta', 'meta/host', `banned/${guest.uid}`]) {
    await refused(`a stranger reading ${place}`, stranger, 'GET', `${path}/${place}`);
  }
  // What tells a code that is wrong from a jam that is closed.
  const rules = await allowed('asking whether a jam is closed', stranger, 'GET', `${path}/meta/rules`);
  check('the rules come back', rules?.locked === false, JSON.stringify(rules));
  await allowed('asking whether you are banned', stranger, 'GET', `${path}/banned/${stranger.uid}`);
  await refused('asking it signed out', null, 'GET', `${path}/meta/rules`);
}

// A closed jam.
{
  const code = await jam();
  const path = `jams/${code}`;
  await allowed('closing the jam', host, 'PUT', `${path}/meta/rules`, { ...RULES, locked: true });
  await refused('joining a closed jam', stranger, 'PUT', `${path}/members/${stranger.uid}`, person('S'));
  await allowed('a member staying', guest, 'PUT', `${path}/members/${guest.uid}`, person('G'));
  await allowed('leaving a closed jam', guest, 'DELETE', `${path}/members/${guest.uid}`);
  await refused('coming back to it', guest, 'PUT', `${path}/members/${guest.uid}`, person('G'));
  await allowed('opening it', host, 'PUT', `${path}/meta/rules`, RULES);
  await allowed('joining again', guest, 'PUT', `${path}/members/${guest.uid}`, person('G'));
}

// Members.
{
  const code = await jam();
  const at = (who) => `jams/${code}/members/${who.uid}`;
  await refused('join as someone else', guest, 'PUT', at(stranger), person('X'));
  await refused('rename someone else', guest, 'PUT', `${at(friend)}/name`, 'X');
  await refused('the host renaming someone', host, 'PUT', `${at(friend)}/name`, 'X');
  await refused('remove someone as a guest', guest, 'DELETE', at(friend));
  await refused('an empty name', guest, 'PUT', `${at(guest)}/name`, '');
  await refused('a long name', guest, 'PUT', `${at(guest)}/name`, 'x'.repeat(65));
  await refused('a name that is a number', guest, 'PUT', `${at(guest)}/name`, 5);
  await refused('seen in the future', guest, 'PUT', `${at(guest)}/seen`, Date.now() + DAY);
  await refused('joined in the past', guest, 'PUT', `${at(guest)}/joined`, 5);
  await refused('an unknown member field', guest, 'PUT', `${at(guest)}/extra`, 1);
  await refused('removing half an entry', guest, 'DELETE', `${at(guest)}/name`);
  await allowed('rename yourself', guest, 'PUT', `${at(guest)}/name`, 'Nuevo 🎉');
  await allowed('heartbeat', guest, 'PUT', `${at(guest)}/seen`, NOW);
  await allowed('leave', guest, 'DELETE', at(guest));
  await refused('heartbeat after leaving', guest, 'PUT', `${at(guest)}/seen`, NOW);
  await allowed('the host removing a member', host, 'DELETE', at(friend));
  await refused('the host leaving without passing it on', host, 'DELETE', at(host));
}

// Meta.
{
  const code = await jam();
  const meta = `jams/${code}/meta`;
  await refused('a guest changing the rules', guest, 'PUT', `${meta}/rules`, RULES);
  await refused('a stranger changing the rules', stranger, 'PUT', `${meta}/rules`, RULES);
  await refused('removing the rules', host, 'DELETE', `${meta}/rules`);
  await refused('a rule that is no boolean', host, 'PUT', `${meta}/rules`, { ...RULES, vote_skip: 1 });
  await refused('changing created', host, 'PUT', `${meta}/created`, NOW);
  await refused('writing all of meta', host, 'PUT', meta, newJam(host).meta);
  await allowed('the host changing the rules', host, 'PUT', `${meta}/rules`, { ...RULES, guests_add: false });
  await refused('taking over from a live host', guest, 'PUT', `${meta}/host`, guest.uid);
  await refused('a guest naming another host', guest, 'PUT', `${meta}/host`, friend.uid);
  await refused('a host who is no member', host, 'PUT', `${meta}/host`, stranger.uid);
  await refused('removing the host', host, 'DELETE', `${meta}/host`);
  await age(code, host, 40_000);
  await refused('taking over after 40 s', guest, 'PUT', `${meta}/host`, guest.uid);
  await age(code, host, 55_000);
  await refused('a stranger taking over', stranger, 'PUT', `${meta}/host`, stranger.uid);
  await refused('naming another in place of a gone host', guest, 'PUT', `${meta}/host`, friend.uid);
  await age(code, friend, 55_000);
  await refused('a gone member taking over', friend, 'PUT', `${meta}/host`, friend.uid);
  await allowed('taking over from a gone host', guest, 'PUT', `${meta}/host`, guest.uid);
  await refused('the old host changing the rules', host, 'PUT', `${meta}/rules`, RULES);
  await allowed('the new host passing it on', guest, 'PUT', `${meta}/host`, friend.uid);
}

// Play.
{
  const code = await jam();
  const play = `jams/${code}/play`;
  await refused('a guest playing without the right', guest, 'PUT', play, playBy(guest));
  await refused('a stranger playing', stranger, 'PUT', play, playBy(stranger));
  await allowed('the host playing', host, 'PUT', play, playBy(host));
  await allowed('the host playing with a next song', host, 'PUT', play, playBy(host, {
    next: song({ uri: 'spotify:episode:4uLU6hMCjMI75M1A2tKUQC', art: undefined }),
    next_key: slot(guest, 24),
  }));
  await allowed("the host playing someone's song", host, 'PUT', play, playBy(host, { added_by: guest.uid }));
  await allowed('the longest added_by', host, 'PUT', play, playBy(host, { added_by: 'x'.repeat(128) }));
  for (const [name, more] of [
    ['a long added_by', { added_by: 'x'.repeat(129) }],
    ['an added_by that is no text', { added_by: 5 }],
    ['by someone else', { by: guest.uid }],
    ['an unknown field', { extra: 1 }],
    ['a time far ahead', { at: Date.now() + 10 * 60_000 }],
    ['a time days ago', { at: Date.now() - 3 * DAY }],
    ['a negative position', { position_ms: -1 }],
    ['a fractional position', { position_ms: 1.5 }],
    ['a position in words', { position_ms: '1' }],
    ['playing as a number', { playing: 1 }],
    ['a bad next key', { next_key: 'x' }],
    ['a next key past the last slot', { next_key: slot(guest, 25) }],
    ['a bad next song', { next: song({ uri: 'spotify:album:4uLU6hMCjMI75M1A2tKUQC' }) }],
    ['a local file', { song: song({ uri: 'spotify:local:a:b:c:1' }) }],
    ['a short id', { song: song({ uri: 'spotify:track:abc' }) }],
    ['an id with more behind it', { song: song({ uri: `${song().uri}/x` }) }],
    ['a web address', { song: song({ uri: 'https://example.com/a.mp3' }) }],
    ['a cover from elsewhere', { song: song({ art: 'https://example.com/i.scdn.co/a' }) }],
    ['a cover from a look-alike', { song: song({ art: 'https://i.scdn.co.example.com/a' }) }],
    ['a long title', { song: song({ title: 'x'.repeat(301) }) }],
    ['a song without a title', { song: song({ title: undefined }) }],
    ['an unknown song field', { song: song({ extra: 1 }) }],
  ]) {
    await refused(`play with ${name}`, host, 'PUT', play, playBy(host, more));
  }
  await refused('removing play', host, 'DELETE', play);
  await allowed('letting guests control', host, 'PUT', `jams/${code}/meta/rules`, {
    ...RULES,
    guests_control: true,
  });
  await allowed('a guest playing with the right', guest, 'PUT', play, playBy(guest));
  await refused('a stranger playing where guests may', stranger, 'PUT', play, playBy(stranger));
}

// Queue and votes.
{
  const code = await jam();
  const root = `jams/${code}`;
  const [mine, theirs] = [slot(guest, 3), slot(friend)];
  await refused('a stranger adding', stranger, 'PUT', `${root}/queue/${slot(stranger)}`, queuedBy(stranger));
  await refused('adding as someone else', guest, 'PUT', `${root}/queue/${mine}`, queuedBy(friend));
  await refused('adding with an old time', guest, 'PUT', `${root}/queue/${mine}`, queuedBy(guest, { at: 5 }));
  for (const [name, key] of [
    ['a free name', 'abc'],
    ["someone else's slot", slot(friend, 7)],
    ['a slot past the last', slot(guest, 25)],
    ['a slot written otherwise', `${guest.uid}_3`],
    ['a slot with more behind it', `${slot(guest)}0`],
    ['a longer uid', `${guest.uid}x_00`],
  ]) {
    await refused(`adding under ${name}`, guest, 'PUT', `${root}/queue/${key}`, queuedBy(guest));
  }
  await refused('adding an unknown field', guest, 'PUT', `${root}/queue/${mine}`, queuedBy(guest, { x: 1 }));
  await refused('writing the whole queue', host, 'PUT', `${root}/queue`, { [slot(host)]: queuedBy(host) });
  await allowed('a guest adding two', guest, 'PATCH', root, {
    [`queue/${mine}`]: queuedBy(guest),
    [`queue/${slot(guest, 24)}`]: queuedBy(guest),
  });
  await allowed('another adding', friend, 'PUT', `${root}/queue/${theirs}`, queuedBy(friend));
  await refused('changing an entry', guest, 'PUT', `${root}/queue/${mine}`, queuedBy(guest));

  const vote = (key, who) => `${root}/votes/${key}/${who.uid}`;
  await allowed('voting', guest, 'PUT', vote(theirs, guest), true);
  await allowed('taking a vote back', guest, 'DELETE', vote(theirs, guest));
  await allowed('voting again', guest, 'PUT', vote(theirs, guest), true);
  await allowed('voting too', friend, 'PUT', vote(mine, friend), true);
  await allowed('the host voting', host, 'PUT', vote(mine, host), true);
  await refused('voting for someone else', guest, 'PUT', vote(mine, friend), true);
  await refused('the host voting for someone else', host, 'PUT', vote(theirs, friend), true);
  await refused("removing someone's vote", guest, 'DELETE', vote(mine, friend));
  await refused('a stranger voting', stranger, 'PUT', vote(mine, stranger), true);
  await refused('a vote that is no yes', guest, 'PUT', vote(mine, guest), false);
  await refused('voting for no entry', guest, 'PUT', vote(slot(friend, 9), guest), true);
  await refused('the adder removing only the votes', guest, 'DELETE', `${root}/votes/${mine}`);

  const without = (key) => ({ [`queue/${key}`]: null, [`votes/${key}`]: null });
  await refused("removing another's song", guest, 'PATCH', root, without(theirs));
  await refused('a stranger removing a song', stranger, 'PATCH', root, without(theirs));
  await allowed('the adder removing a song and its votes', guest, 'PATCH', root, without(mine));
  await allowed('the host removing a song and its votes', host, 'PATCH', root, without(theirs));

  await allowed('forbidding guests to add', host, 'PUT', `${root}/meta/rules`, { ...RULES, guests_add: false });
  await refused('a guest adding without the right', guest, 'PUT', `${root}/queue/${slot(guest, 9)}`, queuedBy(guest));
  await allowed('the host adding still', host, 'PUT', `${root}/queue/${slot(host)}`, queuedBy(host));
}

// Skips and reactions.
{
  const code = await jam();
  const root = `jams/${code}`;
  const skip = (who, serial = 's1') => `${root}/skips/${serial}/${who.uid}`;
  await refused('skipping where nothing plays', guest, 'PUT', skip(guest), true);
  await allowed('playing something to skip', host, 'PUT', `${root}/play`, playBy(host, { serial: 1 }));
  await refused('skipping what comes later', guest, 'PUT', skip(guest, 's2'), true);
  await refused('skipping what is no serial', guest, 'PUT', skip(guest, 's01'), true);
  await allowed('asking to skip', guest, 'PUT', skip(guest), true);
  await allowed('asking to skip too', friend, 'PUT', skip(friend), true);
  await refused('skipping for someone else', guest, 'PUT', skip(host), true);
  await refused('a stranger skipping', stranger, 'PUT', skip(stranger), true);
  await refused('skipping no serial', guest, 'PUT', skip(guest, 'abc'), true);
  await refused('a guest clearing the skips', guest, 'DELETE', `${root}/skips/s1`);
  await allowed('the host clearing the skips', host, 'DELETE', `${root}/skips/s1`);

  for (const serial of [0, 12_345_678, 9_007_199_254_740_991]) {
    await allowed(`playing ${serial}`, host, 'PUT', `${root}/play`, playBy(host, { serial }));
    await allowed(`asking to skip ${serial}`, guest, 'PUT', skip(guest, `s${serial}`), true);
  }
  await refused('skipping what is over', guest, 'PUT', skip(guest), true);

  const at = (who) => `${root}/reactions/${who.uid}`;
  for (const emoji of ['❤️', '🔥', '😂', '🎉', '👏', '😭']) {
    await allowed(`reacting ${emoji}`, guest, 'PUT', at(guest), reactionBy(guest, { emoji }));
  }
  await refused('a second reaction beside the first', guest, 'PUT', `${root}/reactions/another`, reactionBy(guest));
  await refused("reacting in someone's place", guest, 'PUT', at(friend), reactionBy(guest));
  await refused('reacting as someone else', guest, 'PUT', at(guest), reactionBy(friend));
  await refused('reacting with words', guest, 'PUT', at(guest), reactionBy(guest, { emoji: 'hi' }));
  await refused('a stranger reacting', stranger, 'PUT', at(stranger), reactionBy(stranger));
  await refused("removing someone's reaction", friend, 'DELETE', at(guest));
  await allowed('removing your reaction', guest, 'DELETE', at(guest));
  await allowed('reacting again', guest, 'PUT', at(guest), reactionBy(guest));
  await allowed('the host removing a reaction', host, 'DELETE', at(guest));
}

// Removing someone.
{
  const code = await jam({ ...RULES, guests_control: true });
  const root = `jams/${code}`;
  const kick = (who) => ({ [`members/${who.uid}`]: null, [`banned/${who.uid}`]: true });
  const own = slot(guest);
  await allowed('adding before being removed', guest, 'PUT', `${root}/queue/${own}`, queuedBy(guest));
  await refused('a guest banning', guest, 'PATCH', root, kick(friend));
  await refused('a stranger banning', stranger, 'PUT', `${root}/banned/${guest.uid}`, true);
  await refused('banning who was never here', host, 'PUT', `${root}/banned/${stranger.uid}`, true);
  await refused('the host banning itself', host, 'PUT', `${root}/banned/${host.uid}`, true);
  await allowed('the host removing for good', host, 'PATCH', root, kick(guest));
  await refused('the banned reading', guest, 'GET', root);
  const banned = await allowed('the banned asking why', guest, 'GET', `${root}/banned/${guest.uid}`);
  check('the ban comes back', banned === true, banned);
  await refused('the banned returning', guest, 'PUT', `${root}/members/${guest.uid}`, person('G'));
  await refused('the banned lifting it', guest, 'DELETE', `${root}/banned/${guest.uid}`);
  await refused('the banned playing', guest, 'PUT', `${root}/play`, playBy(guest));
  await refused('the banned adding', guest, 'PUT', `${root}/queue/${slot(guest, 9)}`, queuedBy(guest));
  await refused('the banned removing its song', guest, 'DELETE', `${root}/queue/${own}`);
  await refused('the banned voting', guest, 'PUT', `${root}/votes/${own}/${guest.uid}`, true);
  await refused('the banned skipping', guest, 'PUT', `${root}/skips/s1/${guest.uid}`, true);
  await refused('the banned reacting', guest, 'PUT', `${root}/reactions/${guest.uid}`, reactionBy(guest));
  await refused('the banned as host', host, 'PUT', `${root}/meta/host`, guest.uid);
  await refused('the banned ending the jam', guest, 'DELETE', root);
}

// Leaving and ending.
{
  const code = await jam();
  const root = `jams/${code}`;
  await refused('a guest ending the jam', guest, 'DELETE', root);
  await refused('a stranger ending the jam', stranger, 'DELETE', root);
  await allowed('a host leaving and passing it on', host, 'PATCH', root, {
    'meta/host': guest.uid,
    [`members/${host.uid}`]: null,
  });
  await refused('someone who left reading on', host, 'GET', root);
  await refused('the host before ending the jam', host, 'DELETE', root);
  await allowed('the host ending the jam', guest, 'DELETE', root);
  await refused('heartbeat in an ended jam', friend, 'PUT', `${root}/members/${friend.uid}/seen`, NOW);
  await refused('playing in an ended jam', guest, 'PUT', `${root}/play`, playBy(guest));

  const left = await jam();
  await age(left, host, 55_000);
  await refused('a stranger removing a jam without host', stranger, 'DELETE', `jams/${left}`);
  await allowed('the last member removing a jam without host', guest, 'DELETE', `jams/${left}`);
}

// Listening along.
{
  const key = newBeacon();
  const root = `along/${key}`;
  const listener = (who) => `listening/${key}/${who.uid}`;
  const beacon = (who) => ({ owner: who.uid, play: playBy(who), seen: NOW });
  await refused('listening where nobody shares', guest, 'PUT', listener(guest), person('G'));
  await refused('sharing without signing in', null, 'PATCH', root, beacon(host));
  await refused('sharing as someone else', guest, 'PATCH', root, beacon(host));
  await refused('sharing under a bad key', host, 'PATCH', 'along/spotify', beacon(host));
  await refused('sharing without seen', host, 'PATCH', root, { owner: host.uid });
  await refused('an unknown field', host, 'PATCH', root, { ...beacon(host), extra: 1 });
  await allowed('sharing', host, 'PATCH', root, beacon(host));
  await allowed('sharing on', host, 'PATCH', root, { play: playBy(host), seen: NOW });
  await allowed("sharing someone's song", host, 'PUT', `${root}/play`, playBy(host, { added_by: guest.uid }));
  await refused('sharing with a long added_by', host, 'PUT', `${root}/play`, playBy(host, { added_by: 'x'.repeat(129) }));
  await refused('sharing with an added_by that is no text', host, 'PUT', `${root}/play`, playBy(host, { added_by: true }));
  await allowed('sharing silence', host, 'PATCH', root, { play: null, seen: NOW });
  await refused('seen far ahead', host, 'PUT', `${root}/seen`, Date.now() + DAY);
  await refused("writing another's beacon", guest, 'PATCH', root, beacon(guest));
  await refused("playing on another's beacon", guest, 'PUT', `${root}/play`, playBy(guest));
  await refused("refreshing another's beacon", guest, 'PUT', `${root}/seen`, NOW);
  await refused("removing another's beacon", guest, 'DELETE', root);
  await allowed('reading a beacon by its key', stranger, 'GET', root);
  await refused('reading a beacon without signing in', null, 'GET', root);
  await allowed('listening along', guest, 'PUT', listener(guest), person('G'));
  await allowed('listening on', guest, 'PUT', `${listener(guest)}/seen`, NOW);
  await refused('listening as someone else', guest, 'PUT', listener(friend), person('F'));
  await refused('listeners under the beacon', host, 'PUT', `${root}/listeners/${host.uid}`, person('H'));
  const names = await allowed('the owner reading who listens', host, 'GET', `listening/${key}`);
  check('the listener is there', names?.[guest.uid]?.name === 'G', JSON.stringify(names));
  await refused('a stranger reading who listens', stranger, 'GET', `listening/${key}`);
  await refused('a listener reading who listens', guest, 'GET', `listening/${key}`);
  await refused('reading one listener', stranger, 'GET', listener(guest));
  await refused("a stranger removing someone's entry", stranger, 'DELETE', listener(guest));
  await refused('the owner renaming a listener', host, 'PUT', `${listener(guest)}/name`, 'X');
  await refused('the owner making up a listener', host, 'PUT', listener(friend), person('F'));
  await allowed('the owner removing a listener', host, 'DELETE', listener(guest));
  await allowed('listening along again', guest, 'PUT', listener(guest), person('G'));
  await allowed('listening no more', guest, 'DELETE', listener(guest));
  await admin(`${root}/seen`, Date.now() - 29 * DAY);
  await refused('taking a beacon after 29 days', guest, 'PATCH', root, beacon(guest));
  await admin(`${root}/seen`, Date.now() - 31 * DAY);
  await allowed('taking a beacon after 31 days', guest, 'PATCH', root, beacon(guest));
  await refused('the owner before', host, 'PATCH', root, beacon(host));
  await allowed('removing your beacon', guest, 'DELETE', root);
}

// Priorities, which hold data beside the data.
{
  const code = newCode();
  const root = `jams/${code}`;
  const high = (value) => ({ ...value, '.priority': 1 });
  const valued = (value) => ({ '.value': value, '.priority': 'x'.repeat(1000) });
  await free(host);
  const made = newJam(host);
  for (const [name, jam] of [
    ['the jam', high(made)],
    ['its meta', { ...made, meta: high(made.meta) }],
    ['its members', { ...made, members: high(made.members) }],
    ['a member', { ...made, members: { [host.uid]: high(person('A')) } }],
    ['its host', { ...made, meta: { ...made.meta, host: valued(host.uid) } }],
    ['a rule', { ...made, meta: { ...made.meta, rules: { ...RULES, locked: valued(false) } } }],
  ]) {
    await refused(`a priority on ${name}`, host, 'PATCH', '', creation(code, jam, host));
  }
  await refused('a priority on the pointer', host, 'PATCH', '', {
    ...creation(code, made, host),
    [`hosts/${host.uid}`]: valued(code),
  });
  await allowed('create without priorities', host, 'PATCH', '', creation(code, made, host));
  const put = (name, path, value) => refused(`a priority on ${name}`, host, 'PUT', path, value);
  await put('a name', `${root}/members/${host.uid}/name`, valued('A'));
  await put('play', `${root}/play`, high(playBy(host)));
  await put('a serial', `${root}/play`, playBy(host, { serial: valued(1) }));
  await put('a title', `${root}/play`, playBy(host, { song: song({ title: valued('A') }) }));
  await put('an entry', `${root}/queue/${slot(host)}`, high(queuedBy(host)));
  await put('its song', `${root}/queue/${slot(host)}`, queuedBy(host, { song: high(song()) }));
  await put('a reaction', `${root}/reactions/${host.uid}`, high(reactionBy(host)));
  await allowed('adding without', host, 'PUT', `${root}/queue/${slot(host)}`, queuedBy(host));
  await put('a vote', `${root}/votes/${slot(host)}/${host.uid}`, valued(true));
  await allowed('playing without', host, 'PUT', `${root}/play`, playBy(host));
  await put('a skip', `${root}/skips/s1/${host.uid}`, valued(true));
  await allowed('someone to ban', guest, 'PUT', `${root}/members/${guest.uid}`, person('G'));
  await put('a ban', `${root}/banned/${guest.uid}`, valued(true));
  for (const path of ['', '/meta', '/meta/rules', '/members', `/members/${host.uid}`, '/play', '/queue', `/queue/${slot(host)}`]) {
    await put(`${path || 'the jam'} afterwards`, `${root}${path}/.priority`, 1);
  }
  const beacon = newBeacon();
  await put('a beacon', `along/${beacon}`, high({ owner: host.uid, seen: NOW }));
  await refused('a priority on an owner', host, 'PATCH', `along/${beacon}`, { owner: valued(host.uid), seen: NOW });
  await allowed('sharing without', host, 'PATCH', `along/${beacon}`, { owner: host.uid, seen: NOW });
  await put('a listener', `listening/${beacon}/${host.uid}`, high(person('A')));
  await put('the clock', `clock/${host.uid}`, { '.value': NOW, '.priority': 1 });
}

// The clock.
{
  const time = await allowed('asking the time', host, 'PUT', `clock/${host.uid}`, NOW);
  check('the time comes back', Math.abs(time - Date.now()) < 60_000, time);
  await refused("someone else's clock", host, 'PUT', `clock/${guest.uid}`, NOW);
  await refused('reading another clock', host, 'GET', `clock/${guest.uid}`);
  await refused('a made-up time', host, 'PUT', `clock/${host.uid}`, 5);
  await refused('storing something', host, 'PUT', `clock/${host.uid}`, 'hello');
}

// Chat.
{
  const said = (who, more = {}) => ({ text: 'Hello', name: 'A', by: who.uid, at: NOW, ...more });
  const code = await jam();
  const chat = `jams/${code}/chat`;
  const at = (who, number = 0) => `${chat}/${slot(who, number)}`;
  await allowed('a message', guest, 'PUT', at(guest), said(guest));
  await allowed('the next in its place', guest, 'PUT', at(guest), said(guest, { text: '👋🏽' }));
  await allowed('a song without words', guest, 'PUT', at(guest, 19), said(guest, { text: '', song: song() }));
  await refused('nothing at all', guest, 'PUT', at(guest, 1), said(guest, { text: '' }));
  await refused('a place too many', guest, 'PUT', at(guest, 20), said(guest));
  await refused('a long one', guest, 'PUT', at(guest, 1), said(guest, { text: 'a'.repeat(501) }));
  await refused('a number', guest, 'PUT', at(guest, 1), said(guest, { text: 5 }));
  await refused('a made-up time', guest, 'PUT', at(guest, 1), said(guest, { at: 5 }));
  await refused('more than a message has', guest, 'PUT', at(guest, 1), said(guest, { x: 1 }));
  await refused('a song from elsewhere', guest, 'PUT', at(guest, 1), said(guest, { song: song({ uri: 'https://x' }) }));
  await refused('as somebody else', guest, 'PUT', at(guest, 1), said(friend));
  await refused("in somebody else's place", guest, 'PUT', at(friend), said(guest));
  await refused("over somebody else's", host, 'PUT', at(guest), said(host));
  await refused('from outside', stranger, 'PUT', at(stranger), said(stranger));
  await refused('reading from outside', stranger, 'GET', chat);
  await refused("taking away another's", friend, 'DELETE', at(guest));
  await refused('taking away everything', host, 'DELETE', chat);
  await allowed('taking away your own', guest, 'DELETE', at(guest, 19));
  await allowed('the host taking one away', host, 'DELETE', at(guest));
  await allowed('removing someone', host, 'PATCH', `jams/${code}`, {
    [`members/${guest.uid}`]: null, [`banned/${guest.uid}`]: true, [`chat/${slot(guest)}`]: null,
  });
  await refused('from someone removed', guest, 'PUT', at(guest), said(guest));
  await free(host);
  const stuffed = { ...newJam(host), chat: { [slot(host)]: said(host) } };
  await refused('a jam that starts with chat', host, 'PATCH', '', creation(newCode(), stuffed, host));
}

// Friends.
{
  const [ann, ben, cat] = await Promise.all([1, 2, 3].map(signUp));
  const known = (name = 'A') => ({ name, since: NOW });
  const letter = (kind, more = {}) => ({ kind, name: 'A', at: NOW, ...more });
  const box = (to, from) => `inbox/${to.uid}/${from.uid}`;
  const pair = (who, code) => ({ [`friend_codes/${code}`]: who.uid, [`friend_code_of/${who.uid}`]: code });

  // Codes: one each.
  const code = newCode();
  await refused('a code nobody knows whose', ben, 'PUT', `friend_codes/${code}`, ben.uid);
  await refused('a code without itself', ben, 'PUT', `friend_code_of/${ben.uid}`, code);
  await allowed('a friend code', ben, 'PATCH', '', pair(ben, code));
  await refused('a code that is taken', ann, 'PATCH', '', pair(ann, code));
  await refused('a second one', ben, 'PATCH', '', pair(ben, newCode()));
  await refused("a code for someone else", ann, 'PATCH', '', pair(ben, newCode()));
  const looked = await allowed('looking one up', ann, 'GET', `friend_codes/${code}`);
  check('it says whose', looked === ben.uid, looked);
  await refused('listing them', ann, 'GET', 'friend_codes');
  await refused("whose code is whose", ann, 'GET', `friend_code_of/${ben.uid}`);
  await refused('taking away only the code', ben, 'DELETE', `friend_codes/${code}`);
  await refused("taking away another's", ann, 'DELETE', `friend_codes/${code}`);

  // Asking.
  await refused('asking out of the blue', ann, 'PUT', box(ben, ann), letter('request'));
  await refused('with a wrong code', ann, 'PUT', box(ben, ann), letter('request', { via: newCode() }));
  await refused("with another's code", ann, 'PUT', box(cat, ann), letter('request', { via: code }));
  await refused('as someone else', ann, 'PUT', box(ben, cat), letter('request', { via: code }));
  await refused('an unknown kind', ann, 'PUT', box(ben, ann), letter('hello', { via: code }));
  await refused('more than a letter has', ann, 'PUT', box(ben, ann), letter('request', { via: code, x: 1 }));
  await refused('an old letter', ann, 'PUT', box(ben, ann), letter('request', { via: code, at: 5 }));
  await allowed('with the code', ann, 'PUT', box(ben, ann), letter('request', { via: code }));
  await refused("reading another's letters", ann, 'GET', `inbox/${ben.uid}`);
  await allowed('reading your own', ben, 'GET', `inbox/${ben.uid}`);
  await refused('accepting without having been asked', ben, 'PUT', box(ann, ben), letter('accept'));
  await allowed('listing a friend', ann, 'PUT', `friends/${ann.uid}/${ben.uid}`, known());
  await refused("listing yourself on another's", ann, 'PUT', `friends/${ben.uid}/${ann.uid}`, known());
  await refused('yourself', ann, 'PUT', `friends/${ann.uid}/${ann.uid}`, known());
  await refused('a made-up friendship', ann, 'PUT', `friends/${ann.uid}/${cat.uid}`, { name: 'C', since: 5 });
  await allowed('accepting', ben, 'PUT', box(ann, ben), letter('accept'));
  await allowed('clearing a letter', ben, 'DELETE', box(ben, ann));

  // Inviting: only whoever has you on their list, and only to where you are.
  const jamCode = await jam();
  await allowed('ann joins', ann, 'PUT', `jams/${jamCode}/members/${ann.uid}`, person('Ann'));
  await refused('inviting before they agreed', ann, 'PUT', box(ben, ann), letter('invite', { code: jamCode }));
  await allowed('ben lists ann', ben, 'PUT', `friends/${ben.uid}/${ann.uid}`, known());
  await allowed('inviting', ann, 'PUT', box(ben, ann), letter('invite', { code: jamCode }));
  await refused('inviting to a jam you are not in', ben, 'PUT', box(ann, ben), letter('invite', { code: jamCode }));
  await refused('inviting to nothing', ann, 'PUT', box(ben, ann), letter('invite'));
  await refused('a stranger inviting', cat, 'PUT', box(ben, cat), letter('invite', { code: jamCode }));
  await allowed('taking it back', ann, 'DELETE', box(ben, ann));

  // Whoever is in the same jam can ask too.
  await refused('by a jam only one is in', cat, 'PUT', box(ann, cat), letter('request', { via: jamCode }));
  await allowed('cat joins', cat, 'PUT', `jams/${jamCode}/members/${cat.uid}`, person('Cat'));
  await allowed('by the jam both are in', cat, 'PUT', box(ann, cat), letter('request', { via: jamCode }));

  // Who is here is for friends.
  await refused('here in a jam you are not in', ben, 'PUT', `presence/${ben.uid}`, { name: 'B', seen: NOW, code: jamCode });
  await allowed('here', ann, 'PUT', `presence/${ann.uid}`, { name: 'A', seen: NOW, code: jamCode });
  await refused('here some other time', ann, 'PUT', `presence/${ann.uid}`, { name: 'A', seen: 5 });
  await refused('here for another', ann, 'PUT', `presence/${ben.uid}`, { name: 'A', seen: NOW });
  await allowed('a friend looks', ben, 'GET', `presence/${ann.uid}`);
  await refused('a stranger looks', cat, 'GET', `presence/${ann.uid}`);
  await allowed('whether they have you', ann, 'GET', `friends/${ben.uid}/${ann.uid}`);
  await refused('whom else they have', cat, 'GET', `friends/${ben.uid}/${ann.uid}`);
  await refused("another's list", ann, 'GET', `friends/${ben.uid}`);

  // Letting go.
  await allowed('taking a friend off', ann, 'DELETE', `friends/${ann.uid}/${ben.uid}`);
  await refused('they look again', ben, 'GET', `presence/${ann.uid}`);
  await allowed('blocking', ben, 'PATCH', '', {
    [`blocked/${ben.uid}/${ann.uid}`]: true, [`friends/${ben.uid}/${ann.uid}`]: null,
  });
  await refused('asking once blocked', ann, 'PUT', box(ben, ann), letter('request', { via: code }));
  await refused('whether you are blocked', ann, 'GET', `blocked/${ben.uid}`);
  await refused('blocking for another', ann, 'PUT', `blocked/${ben.uid}/${cat.uid}`, true);
  const next = newCode();
  await allowed('a new code for the old', ben, 'PATCH', '', { ...pair(ben, next), [`friend_codes/${code}`]: null });
  await allowed('no code at all', ben, 'PATCH', '', { [`friend_codes/${next}`]: null, [`friend_code_of/${ben.uid}`]: null });
}

console.log(`${passed} passed, ${failed} failed`);
process.exitCode = failed ? 1 : 0;
