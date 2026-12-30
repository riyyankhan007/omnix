"""Concrete execution of a straight-line subset. Loans point to heap IDs."""
class Invalid(Exception):
    pass


def require(condition):
    if not condition:
        raise Invalid


class Machine:
    def __init__(self):
        self.slots = {}
        self.objects = {}  # allocation id -> owning region (None for heap)
        self.region = None
        self.refs = {}
        self.serial = 0
        self.destroyed = set()

    def release(self, obj):
        require(obj in self.objects and obj not in self.destroyed)
        require(all(ptr != obj for ptr, _ in self.refs.values()))
        self.destroyed.add(obj)
        del self.objects[obj]

    def execute(self, instruction):
        op, *args = instruction.split()
        if op == 'open':
            require(self.region is None)
            self.region = object()
        elif op == 'close':
            require(self.region is not None)
            for slot, obj in list(self.slots.items()):
                if self.objects[obj] is self.region:
                    self.release(obj)
                    del self.slots[slot]
            self.region = None
        elif op in ('ok', 'err'):
            require(not self.objects and not self.refs and self.region is None)
        elif op in ('use', 'end', 'edit'):
            reg, = args
            require(reg in self.refs)
            obj, exclusive = self.refs[reg]
            require(obj in self.objects and (exclusive or op != 'edit'))
            if op == 'end':
                del self.refs[reg]
        elif op in ('init', 'alloc'):
            slot, = args
            require(slot not in self.slots and (op == 'init' or self.region is not None))
            self.serial += 1
            self.slots[slot] = self.serial
            self.objects[self.serial] = self.region if op == 'alloc' else None
        else:
            slot = args[-1] if op in ('mut', 'share') else args[0]
            require(slot in self.slots)
            obj = self.slots[slot]
            for ptr, exclusive in self.refs.values():
                if ptr == obj:
                    require(not exclusive and op in ('share', 'read'))
            if op in ('mut', 'share'):
                require(args[0] not in self.refs)
                self.refs[args[0]] = obj, op == 'mut'
            elif op == 'move':
                require(args[1] not in self.slots)
                self.slots[args[1]] = self.slots.pop(slot)
            elif op in ('drop', 'send'):
                if op == 'send':
                    require(self.objects[obj] is None)
                self.release(self.slots.pop(slot))
            else:
                require(op in ('read', 'write'))


def accepts(program):
    machine = Machine()
    try:
        for instruction in program.split(';'):
            machine.execute(instruction)
        return True
    except Invalid:
        return False


def generate(rng):
    machine = Machine()
    program = []
    for _ in range(rng.randint(3, 45)):
        places = ['z', 'x.a', 'x.b', 'y.a']
        p, q = rng.sample(places, 2)
        r = rng.choice('abc')
        options = ['open', 'close', 'move '+p+' '+q]
        options += [op+' '+p for op in ('init', 'alloc', 'drop', 'read', 'write', 'send')]
        options += [op+' '+r+' '+p for op in ('share', 'mut')]
        options += [op+' '+r for op in ('end', 'use', 'edit')]
        if machine.refs:
            options.append('end '+rng.choice(list(machine.refs)))
        if machine.slots:
            options.append('drop '+rng.choice(list(machine.slots)))
        rng.shuffle(options)
        for instruction in options:
            if accepts(';'.join(program+[instruction])):
                machine.execute(instruction)
                program.append(instruction)
                break
    program.extend('end '+r for r in machine.refs)
    program.extend('drop '+p for p in machine.slots)
    if machine.region is not None:
        program.append('close')
    if rng.random() < .55:
        program.insert(rng.randrange(len(program)+1), rng.choice(options))
    return ';'.join(program+[rng.choice(['ok','err'])])
