"""Independent concrete path interpreter for the generated CFG language.

Every branch gets a private heap. No abstract state union or fixed point.
Only finite templates are generated. Arbitrary IR is never sent here.
"""
from copy import deepcopy
import random
from model import Invalid, require

HEADER = ('v2 type Inner left:Resource right:Resource;type Outer nest:Inner tail:Resource;'
          'let item Outer;let tmp Resource;let result Resource;let extra Resource;'
          'fn pass own Resource Resource;fn inspect borrow Resource Unit;'
          'fn destroy own Resource Unit|')
LEAVES = ('item.nest.left', 'item.nest.right', 'item.tail')


class World:
    def __init__(self):
        self.slots = {}
        self.heap = {}  # identity -> list of active reference handles
        self.refs = {}
        self.scopes = []
        self.rounds = {}
        self.freed = set()
        self.counter = 0

    def destroy(self, identity):
        require(identity in self.heap and identity not in self.freed)
        require(not self.heap.pop(identity))
        self.freed.add(identity)

    def take(self, place):
        require(place in self.slots)
        identity = self.slots.pop(place)
        require(not self.heap[identity])
        return identity

    def call(self, name, actual, dest, success):
        # Interpret the three concrete callees in a private frame.
        require(actual in self.slots)
        if name == 'inspect':
            require(all(not exclusive for _, exclusive in self.heap[self.slots[actual]]))
            return
        frame = {'param': self.take(actual)}
        require(not any(frame['param'] in ids for _, ids in self.scopes))
        if name == 'pass' and success:
            require(dest not in self.slots)
            self.slots[dest] = frame.pop('param')
        else:
            self.destroy(frame.pop('param'))
        require(not frame)

    def execute(self, inst):
        op, *args = inst.split()
        p = args[-1] if args else ''
        if op == 'open':
            require(all(name != p for name, _ in self.scopes))
            self.scopes.append((p, set()))
        elif op == 'close':
            require(self.scopes and self.scopes[-1][0] == p)
            _, ids = self.scopes.pop()
            for k, obj in list(self.slots.items()):
                if obj in ids:
                    self.destroy(self.slots.pop(k))
        elif op in ('share', 'mut'):
            handle = args[0]
            require(p in self.slots and handle not in self.refs)
            obj = self.slots[p]
            require(not self.heap[obj] or (op == 'share' and
                                           not any(e for _, e in self.heap[obj])))
            self.heap[obj].append((handle, op == 'mut'))
            self.refs[handle] = obj
        elif op in ('end', 'use'):
            require(p in self.refs)
            obj = self.refs[p]
            require(obj in self.heap)
            if op == 'end':
                self.heap[obj] = [pair for pair in self.heap[obj] if pair[0] != p]
                del self.refs[p]
        elif op == 'move':
            require(p not in self.slots)
            self.slots[p] = self.take(args[0])
        elif op in ('init', 'alloc', 'drop', 'write', 'read'):
            fields = [f for f in LEAVES if f.startswith(p+'.')] or [p]
            for field in fields:
                if op in ('init', 'alloc'):
                    require(field not in self.slots)
                    self.counter += 1
                    self.heap[self.counter] = []
                    self.slots[field] = self.counter
                    if op == 'alloc':
                        require(self.scopes)
                        self.scopes[-1][1].add(self.counter)
                elif op == 'drop':
                    self.destroy(self.take(field))
                else:
                    require(field in self.slots)
                    for _, exclusive in self.heap[self.slots[field]]:
                        require(op == 'read' and not exclusive)
        else:
            raise ValueError(inst)


def accepts(ops):
    def explore(world, pc, fuel):
        if fuel == 0:
            raise RuntimeError('generator exceeded path budget')
        require(0 <= pc < len(ops))
        op, *args = ops[pc].split()
        if op in ('ok', 'err'):
            require(not world.scopes and not world.heap and not world.refs)
            return
        if op == 'invoke':
            name, src, dest, yes, no = args
            for success, target in [(False, no), (True, yes)]:
                child = deepcopy(world)
                child.call(name, src, dest, success)
                explore(child, int(target), fuel-1)
            return
        if op in ('if', 'raise'):
            explore(deepcopy(world), int(args[0]), fuel-1)
        elif op == 'goto':
            return explore(world, int(args[0]), fuel-1)
        elif op == 'repeat':
            remaining = world.rounds.setdefault(pc, int(args[0]))
            if remaining:
                world.rounds[pc] -= 1
                return explore(world, int(args[1]), fuel-1)
            del world.rounds[pc]
        else:
            world.execute(ops[pc])
        explore(world, pc+1, fuel-1)

    try:
        explore(World(), 0, 128)
        return True
    except Invalid:
        return False


def generate(seed, count):
    rng = random.Random(seed)
    emitted = set()
    for _ in range(count*50):
        a, b, c = rng.sample(LEAVES, 3)
        variant = rng.choice(['pass', 'destroy', 'inspect'])
        dest = 'result' if variant == 'pass' else '_'
        ops = []
        marks = {}

        def mark(label):
            marks[label] = str(len(ops))

        def emit(*items):
            ops.extend(items)

        emit('init '+a, 'open outer', 'alloc '+b, 'open inner', 'alloc '+c)
        if rng.choice([True, False]):
            emit('share live@1 '+b)
        else:
            emit('mut live@1 '+b)
        emit('if $other')
        if rng.randrange(2):
            emit('move '+a+' tmp', 'move tmp '+a)
        else:
            emit('drop '+a, 'init '+a)
        if rng.randrange(10) == 0:
            emit('drop '+a)
        emit('goto $join')
        mark('other')
        emit(rng.choice(['read '+a, 'write '+c, 'read '+c, 'write '+a, 'use live@1']))
        if rng.randrange(12) == 0:
            emit('end live@1')
        mark('join')
        emit('use live@1')
        mark('loop')
        if rng.randrange(2):
            emit('if $step', 'read '+c)
            mark('step')
        emit(rng.choice(['read '+a, 'write '+c, 'use live@1', 'read '+c]))
        emit('move '+a+' tmp')
        if rng.randrange(9):
            emit('move tmp '+a)
        emit(f'repeat {rng.randint(1,4)} $loop')
        if rng.randrange(10) == 0:
            emit('write '+b)
        emit('end live@1', 'close inner')
        if rng.randrange(10) == 0:
            emit('read '+c)
        if rng.randrange(2):
            emit('raise $unwind')
        emit(f'invoke {variant} {a} {dest} $success $failure')
        mark('success')
        if variant == 'pass':
            emit('drop result')
        elif variant == 'inspect':
            emit('drop '+a)
        if rng.randrange(9):
            emit('close outer')
        emit('ok')
        mark('failure')
        if variant == 'inspect' or rng.randrange(9) == 0:
            emit('drop '+a)
        emit('close outer', 'err')
        if 'raise $unwind' in ops:
            mark('unwind')
            emit('close outer', 'drop '+a, 'err')
        program = [' '.join(marks[w[1:]] if w.startswith('$') else w
                            for w in inst.split()) for inst in ops]
        key = tuple(program)
        if key not in emitted:
            emitted.add(key)
            yield program
            if len(emitted) == count:
                return
    raise RuntimeError('requested too many unique graphs')
