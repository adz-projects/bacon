import { beforeEach, describe, expect, it, vi } from 'vitest';
import { ipc, onAskDelta, onAskDone, onAskStatus } from '@/lib/ipc';
import type { AskDone, AskStatusEvent, HistoryMessage } from '@/lib/types';
import { useChatStore } from './chatStore';

vi.mock('@/lib/ipc', () => ({
  ipc: {
    askSend: vi.fn(async () => {}),
    askRunning: vi.fn(async () => false),
    compileSend: vi.fn(async () => 'Compile “A” into one new note.'),
    conversationHistory: vi.fn(async () => []),
    deleteConversation: vi.fn(async () => {}),
    stopTurn: vi.fn(async () => {}),
    undoChanges: vi.fn(async () => {}),
  },
  onAskDelta: vi.fn(async () => () => {}),
  onAskStatus: vi.fn(async () => () => {}),
  onAskDone: vi.fn(async () => () => {}),
}));

const said = (role: 'user' | 'assistant', text: string): HistoryMessage => ({
  role,
  text,
  citations: [],
});
const past = [said('user', 'first?'), said('assistant', 'one')];
const history = vi.mocked(ipc.conversationHistory);
const store = () => useChatStore.getState();
const chat = (id = 'c') => store().chats[id];
const settled = () => new Promise((r) => setTimeout(r));

await store().init();
const delta = (text: string, id = 'c') =>
  vi.mocked(onAskDelta).mock.calls[0][0]({ conversation_id: id, text });
const status = (text: string, phase: AskStatusEvent['phase'], id = 'c') =>
  vi.mocked(onAskStatus).mock.calls[0][0]({ conversation_id: id, status: text, phase });
const done = (over: Partial<AskDone> = {}) =>
  vi.mocked(onAskDone).mock.calls[0][0]({
    conversation_id: 'c',
    text: 'two',
    error: null,
    citations: [],
    changes: null,
    ...over,
  });

beforeEach(async () => {
  for (const f of Object.values(ipc)) vi.mocked(f as () => void).mockClear();
  history.mockReset().mockResolvedValue(past);
  vi.mocked(ipc.askRunning).mockResolvedValue(false);
  useChatStore.setState({ chats: {}, current: {}, removals: 0 });
  await store().load('c');
});

describe('an answer goes on while nobody is looking', () => {
  it('is still there, with what came so far, when its view opens again', async () => {
    await store().ask('c', 'second?', 'Reading…');
    delta('tw');
    // Leaving and coming back: the view loads its conversation again.
    history.mockResolvedValue([...past, said('user', 'second?'), said('assistant', 't')]);
    await store().load('c');
    delta('o');
    expect(chat()).toMatchObject({ busy: true, streaming: 'two' });
    // Not the transcript the engine is in the middle of writing.
    expect(chat().messages).toEqual([...past, said('user', 'second?')]);
  });

  it('ends as the engine has it', async () => {
    await store().ask('c', 'second?', 'Reading…');
    delta('two');
    const whole = [...past, said('user', 'second?'), said('assistant', 'two')];
    history.mockResolvedValue(whole);
    done();
    // No moment without the answer while the transcript is fetched.
    expect(chat()).toMatchObject({ busy: false, streaming: '', messages: whole });
    await settled();
    expect(chat().messages).toEqual(whole);
  });

  it('keeps the answer when the transcript cannot be fetched', async () => {
    await store().ask('c', 'second?', 'Reading…');
    history.mockRejectedValue('engine gone');
    done();
    await settled();
    expect(chat().messages.slice(-1)[0]).toEqual(said('assistant', 'two'));
  });

  it('keeps the changes an answer made, with Undo, for when it is seen', async () => {
    await store().ask('c', 'tidy up', 'Reading…');
    history.mockResolvedValue([...past, said('user', 'tidy up'), said('assistant', 'Done.')]);
    done({
      text: 'Done.',
      changes: { batch_id: 'b', lines: [{ text: 'Renamed', applied: true }] },
    });
    await settled();
    await store().load('c');
    expect(chat().changes[3]).toMatchObject({ batch_id: 'b', undone: false });
    await store().undo('c', 3);
    expect(ipc.undoChanges).toHaveBeenCalledWith('b');
    expect(chat().changes[3].undone).toBe(true);
  });
});

describe('one question at a time', () => {
  it('does not send a second while the first is being answered', async () => {
    await store().ask('c', 'second?', 'Reading…');
    expect(await store().ask('c', 'third?', 'Reading…')).toBe(false);
    expect(ipc.askSend).toHaveBeenCalledTimes(1);
    // Another conversation is not held up by it.
    expect(await store().ask('d', 'other?', 'Reading…')).toBe(true);
  });

  it('puts things back when the question is not taken, and shows why', async () => {
    vi.mocked(ipc.askSend).mockRejectedValueOnce('This chat is still answering');
    vi.mocked(ipc.askRunning).mockResolvedValue(true);
    expect(await store().ask('c', 'second?', 'Reading…')).toBe(false);
    await settled();
    // It was busy with another window's question: Stop is offered here too.
    expect(chat()).toMatchObject({
      messages: past,
      busy: true,
      error: 'This chat is still answering',
    });
  });
});

describe('an answer begun elsewhere', () => {
  it('shows as running, without half a text', async () => {
    delta('…end of a sentence.');
    delta(' More.');
    expect(chat()).toMatchObject({ busy: true, followed: false, streaming: '' });
    expect(chat().tracker?.status).toBeTruthy();
  });

  it('is followed when this window saw it begin', () => {
    status('Getting context…', 'prep');
    delta('Hello');
    expect(chat()).toMatchObject({ busy: true, streaming: 'Hello' });
  });

  it('is found when the conversation opens', async () => {
    vi.mocked(ipc.askRunning).mockResolvedValue(true);
    await store().load('d');
    expect(chat('d').busy).toBe(true);
  });

  it('that ends while the messages are being fetched does not stay running', async () => {
    vi.mocked(ipc.askRunning).mockResolvedValue(true);
    const loading = store().load('c');
    done();
    await loading;
    await settled();
    expect(chat().busy).toBe(false);
  });
});

it('a compile shows its request as the backend worded it', async () => {
  await store().compile('c', ['n1'], 'Reading selected item…');
  expect(chat().messages.slice(-1)[0]).toEqual(said('user', 'Compile “A” into one new note.'));
  expect(chat().busy).toBe(true);
});

it('says why the messages could not be shown, and clears that once they are', async () => {
  history.mockRejectedValueOnce('The engine is not running');
  await store().load('d');
  expect(chat('d').loadError).toBe('The engine is not running');
  await store().load('d');
  expect(chat('d').loadError).toBeNull();
});

it('a deleted conversation is no longer the one on screen', async () => {
  store().setCurrent('library', 'c');
  store().setCurrent('folder_a', 'd');
  await store().remove('c');
  expect(store().current).toEqual({ folder_a: 'd' });
  expect(chat()).toBeUndefined();
  expect(store().removals).toBe(1);
});
