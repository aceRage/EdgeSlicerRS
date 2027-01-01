#!/usr/bin/env python3
"""Writes the STEP files the tests of `edge-step` read.

One small file for each kind of surface, curve, unit and assembly, of a
shape whose volume and area a formula gives. `expected.tsv` beside them holds
for each: its name, the number of bodies, the volume, the area and the size
of the box around it ("-" where there is no formula).

    tools/make_step.py [folder]     (crates/edge-step/tests/files)
    tools/make_step.py --check      whether the files are what this writes
"""

import math
import os
import sys

PI = math.pi
CASES = {}


def case(function):
    CASES[function.__name__] = function
    return function


class Step:
    """A file while it is written: entities get their numbers in order."""

    def __init__(self, unit="mm", degrees=False, schema="AUTOMOTIVE_DESIGN { 1 0 10303 214 1 1 1 1 }"):
        self.rows, self.schema = [], schema
        self.held = {}
        self.context = self.units(unit, degrees)

    def add(self, text):
        self.rows.append(text)
        return len(self.rows)

    def once(self, text):
        if text not in self.held:
            self.held[text] = self.add(text)
        return self.held[text]

    def units(self, unit="mm", degrees=False):
        a = self.add
        si = lambda prefix: a(f"(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT({prefix},.METRE.))")
        if unit == "inch":
            size = a(f"LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(25.4),#{si('.MILLI.')})")
            dimension = a("DIMENSIONAL_EXPONENTS(1.,0.,0.,0.,0.,0.,0.)")
            long = a(f"(CONVERSION_BASED_UNIT('INCH',#{size})LENGTH_UNIT()NAMED_UNIT(#{dimension}))")
        else:
            long = si({"mm": ".MILLI.", "m": "$", "cm": ".CENTI."}[unit])
        angle = a("(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.))")
        if degrees:
            size = a(f"PLANE_ANGLE_MEASURE_WITH_UNIT(PLANE_ANGLE_MEASURE({n(PI / 180)}),#{angle})")
            dimension = a("DIMENSIONAL_EXPONENTS(0.,0.,0.,0.,0.,0.,0.)")
            angle = a(f"(CONVERSION_BASED_UNIT('DEGREE',#{size})NAMED_UNIT(#{dimension})PLANE_ANGLE_UNIT())")
        solid = a("(NAMED_UNIT(*)SI_UNIT($,.STERADIAN.)SOLID_ANGLE_UNIT())")
        close = a(f"UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.E-06),#{long},'distance_accuracy_value','')")
        return a(
            f"(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#{close}))"
            f"GLOBAL_UNIT_ASSIGNED_CONTEXT((#{long},#{angle},#{solid}))REPRESENTATION_CONTEXT('',''))"
        )

    # Points and placements.
    def point(self, p):
        return self.once(f"CARTESIAN_POINT('',({', '.join(map(n, p))}))")

    def direction(self, d):
        return self.once(f"DIRECTION('',({', '.join(map(n, d))}))")

    def axes(self, at=(0, 0, 0), z=(0, 0, 1), x=(1, 0, 0)):
        return self.add(f"AXIS2_PLACEMENT_3D('',#{self.point(at)},#{self.direction(z)},#{self.direction(x)})")

    def vector(self, d, long=1.0):
        return self.add(f"VECTOR('',#{self.direction(d)},{n(long)})")

    # Curves.
    def line(self, a, b):
        d = [q - p for p, q in zip(a, b)]
        size = math.sqrt(sum(c * c for c in d))
        return self.add(f"LINE('',#{self.point(a)},#{self.vector([c / size for c in d])})")

    def circle(self, r, *axes, **named):
        return self.add(f"CIRCLE('',#{self.axes(*axes, **named)},{n(r)})")

    def ellipse(self, a, b, *axes, **named):
        return self.add(f"ELLIPSE('',#{self.axes(*axes, **named)},{n(a)},{n(b)})")

    def spline(self, degree, points, knots, times, weights=None):
        held = refs(self.point(p) for p in points)
        times, knots = nums(times), "(" + ",".join(map(n, knots)) + ")"
        if weights is None:
            return self.add(
                f"B_SPLINE_CURVE_WITH_KNOTS('',{degree},{held},.UNSPECIFIED.,.F.,.F.,{times},{knots},.UNSPECIFIED.)"
            )
        return self.add(
            f"(BOUNDED_CURVE()B_SPLINE_CURVE({degree},{held},.UNSPECIFIED.,.F.,.F.)"
            f"B_SPLINE_CURVE_WITH_KNOTS({times},{knots},.UNSPECIFIED.)CURVE()GEOMETRIC_REPRESENTATION_ITEM()"
            f"RATIONAL_B_SPLINE_CURVE(({','.join(map(n, weights))}))REPRESENTATION_ITEM(''))"
        )

    # Surfaces.
    def plane(self, *axes, **named):
        return self.add(f"PLANE('',#{self.axes(*axes, **named)})")

    def cylinder(self, r, *axes, **named):
        return self.add(f"CYLINDRICAL_SURFACE('',#{self.axes(*axes, **named)},{n(r)})")

    def cone(self, r, angle, *axes, **named):
        return self.add(f"CONICAL_SURFACE('',#{self.axes(*axes, **named)},{n(r)},{n(angle)})")

    def sphere(self, r, *axes, **named):
        return self.add(f"SPHERICAL_SURFACE('',#{self.axes(*axes, **named)},{n(r)})")

    def torus(self, major, minor, *axes, **named):
        return self.add(f"TOROIDAL_SURFACE('',#{self.axes(*axes, **named)},{n(major)},{n(minor)})")

    def net(self, degrees, rows, knots, times, weights=None):
        held = "(" + ",".join(refs(self.point(p) for p in row) for row in rows) + ")"
        rest = ",".join(nums(t) for t in times) + "," + ",".join("(" + ",".join(map(n, k)) + ")" for k in knots)
        if weights is None:
            return self.add(
                f"B_SPLINE_SURFACE_WITH_KNOTS('',{degrees[0]},{degrees[1]},{held},.UNSPECIFIED.,.F.,.F.,.F.,{rest},.UNSPECIFIED.)"
            )
        w = "(" + ",".join("(" + ",".join(map(n, row)) + ")" for row in weights) + ")"
        return self.add(
            f"(BOUNDED_SURFACE()B_SPLINE_SURFACE({degrees[0]},{degrees[1]},{held},.UNSPECIFIED.,.F.,.F.,.F.)"
            f"B_SPLINE_SURFACE_WITH_KNOTS({rest},.UNSPECIFIED.)GEOMETRIC_REPRESENTATION_ITEM()"
            f"RATIONAL_B_SPLINE_SURFACE({w})REPRESENTATION_ITEM('')SURFACE())"
        )

    # Topology.
    def vertex(self, p):
        return self.once(f"VERTEX_POINT('',#{self.point(p)})")

    def edge(self, a, b, curve=None, same=True):
        """An edge between two places; straight without a curve."""
        curve = curve or self.line(a, b)
        return self.add(f"EDGE_CURVE('',#{self.vertex(a)},#{self.vertex(b)},#{curve},{t(same)})")

    def loop(self, *edges):
        """Edges in the order they are run; a negative one backwards."""
        return self.add(f"EDGE_LOOP('',{refs(self.add(f'ORIENTED_EDGE({q}{q},*,*,#{abs(e)},{t(e > 0)})') for e in edges)})")

    def face(self, surface, *loops, same=True):
        """The first loop is the outer one. A place instead is a point loop."""
        bounds = []
        for k, loop in enumerate(loops):
            if isinstance(loop, tuple):
                loop = self.add(f"VERTEX_LOOP('',#{self.vertex(loop)})")
            elif isinstance(loop, list):
                loop = self.loop(*loop)
            bounds.append(self.add(f"{'FACE_OUTER_BOUND' if k == 0 else 'FACE_BOUND'}('',#{loop},.T.)"))
        return self.add(f"ADVANCED_FACE('',{refs(bounds)},#{surface},{t(same)})")

    def shell(self, faces):
        return self.add(f"CLOSED_SHELL('',{refs(faces)})")

    def solid(self, *faces, name=""):
        return self.add(f"MANIFOLD_SOLID_BREP('{name}',#{self.shell(faces)})")

    # Products.
    def product(self, name, items, context=None, kind="ADVANCED_BREP_SHAPE_REPRESENTATION"):
        """A product with a shape: its definition and its representation."""
        a = self.add
        application = self.once("APPLICATION_CONTEXT('automotive design')")
        product = a(f"PRODUCT('{name}','{name}','',(#{self.once(f'PRODUCT_CONTEXT({q}{q},#{application},{q}mechanical{q})')}))")
        formation = a(f"PRODUCT_DEFINITION_FORMATION('','',#{product})")
        where = self.once(f"PRODUCT_DEFINITION_CONTEXT('part definition',#{application},'design')")
        definition = a(f"PRODUCT_DEFINITION('design','',#{formation},#{where})")
        shape = a(f"PRODUCT_DEFINITION_SHAPE('','',#{definition})")
        items = [self.axes()] + list(items)
        representation = a(f"{kind}('',{refs(items)},#{context or self.context})")
        a(f"SHAPE_DEFINITION_REPRESENTATION(#{shape},#{representation})")
        return definition, representation

    def place(self, parent, child, name, **axes):
        """Puts one product into another."""
        a = self.add
        occurrence = a(f"NEXT_ASSEMBLY_USAGE_OCCURRENCE('{name}','{name}','',#{parent[0]},#{child[0]},$)")
        shape = a(f"PRODUCT_DEFINITION_SHAPE('','',#{occurrence})")
        how = a(f"ITEM_DEFINED_TRANSFORMATION('','',#{self.axes()},#{self.axes(**axes)})")
        relation = a(
            f"(REPRESENTATION_RELATIONSHIP('','',#{child[1]},#{parent[1]})"
            f"REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#{how})SHAPE_REPRESENTATION_RELATIONSHIP())"
        )
        a(f"CONTEXT_DEPENDENT_SHAPE_REPRESENTATION(#{relation},#{shape})")

    def text(self, name):
        rows = "\n".join(f"#{k + 1}={row};" for k, row in enumerate(self.rows))
        return (
            "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION((''),'2;1');\n"
            f"FILE_NAME('{name}','2026-12-24T00:00:00',(''),(''),'tools/make_step.py','','');\n"
            f"FILE_SCHEMA(('{self.schema}'));\nENDSEC;\nDATA;\n{rows}\nENDSEC;\nEND-ISO-10303-21;\n"
        )


q = "'"


def n(value):
    """A number as STEP writes it, with its point."""
    text = repr(round(float(value), 14) + 0.0)
    if "e" in text:
        mantissa, power = text.split("e")
        return f"{mantissa if '.' in mantissa else mantissa + '.'}E{int(power)}"
    return text[:-1] if text.endswith(".0") else text


def nums(values):
    return "(" + ",".join(map(str, values)) + ")"


def refs(numbers):
    return "(" + ",".join(f"#{k}" for k in numbers) + ")"


def t(truth):
    return ".T." if truth else ".F."


def prism(s, outline, low, high, holes=(), arcs=None):
    """The faces of an outline (counter-clockwise corners) drawn up from one
    height to another. `arcs` gives for some legs a centre, a radius and
    whether they turn left. `holes` are centres with radii."""
    arcs = arcs or {}
    count = len(outline)
    bottom, top, rise = [], [], []
    for k, (x, y) in enumerate(outline):
        nx, ny = outline[(k + 1) % count]
        for z, side in ((low, bottom), (high, top)):
            curve = None
            if k in arcs:
                (cx, cy), r, left = arcs[k]
                curve = s.circle(r, (cx, cy, z), (0, 0, 1 if left else -1))
            side.append(s.edge((x, y, z), (nx, ny, z), curve))
        rise.append(s.edge((x, y, low), (x, y, high)))
    faces = []
    for k, (x, y) in enumerate(outline):
        nx, ny = outline[(k + 1) % count]
        loop = [bottom[k], rise[(k + 1) % count], -top[k], -rise[k]]
        if k in arcs:
            (cx, cy), r, left = arcs[k]
            faces.append(s.face(s.cylinder(r, (cx, cy, 0)), loop, same=left))
        else:
            size = math.hypot(nx - x, ny - y)
            along = ((nx - x) / size, (ny - y) / size, 0)
            faces.append(s.face(s.plane((x, y, low), (along[1], -along[0], 0), along), loop))
    rounds = [[], []]
    for (cx, cy), r in holes:
        # The walls of a hole as Parasolid writes them: two rings, no seam.
        rings = [s.edge((cx + r, cy, z), (cx + r, cy, z), s.circle(r, (cx, cy, z))) for z in (low, high)]
        faces.append(s.face(s.cylinder(r, (cx, cy, 0)), [-rings[0]], [rings[1]], same=False))
        rounds[0].append([rings[0]])
        rounds[1].append([-rings[1]])
    faces.append(s.face(s.plane((0, 0, low), (0, 0, -1)), [-e for e in reversed(bottom)], *rounds[0]))
    faces.append(s.face(s.plane((0, 0, high)), top, *rounds[1]))
    return faces


def box(s, low, high):
    (x0, y0, z0), (x1, y1, z1) = low, high
    return prism(s, [(x0, y0), (x1, y0), (x1, y1), (x0, y1)], z0, z1)


def turned_inside_out(s, faces):
    """An oriented shell run the other way, as a hollow is."""
    return s.add(f"ORIENTED_CLOSED_SHELL('',*,#{s.shell(faces)},.F.)")


def one(s, *faces, name="part"):
    s.product(name, [s.solid(*faces)])
    return s


def cap(s, r, z, up, at=(0, 0)):
    """A round of a plane, and its edge, run left about `z`."""
    ring = s.edge((at[0] + r, at[1], z), (at[0] + r, at[1], z), s.circle(r, (at[0], at[1], z)))
    face = s.face(s.plane((at[0], at[1], z), (0, 0, 1 if up else -1)), [ring if up else -ring])
    return ring, face


@case
def block():
    s = Step()
    return one(s, *box(s, (0, 0, 0), (10, 20, 30))), (1, 6000, 2200, (10, 20, 30))


@case
def block_inch():
    s = Step("inch", schema="CONFIG_CONTROL_DESIGN")
    return one(s, *box(s, (1, 0, 0), (2, 2, 0.5))), (1, 25.4**3, 7 * 25.4**2, (25.4, 50.8, 12.7))


@case
def block_metre():
    s = Step("m", schema="AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF { 1 0 10303 442 1 1 4 }")
    return one(s, *box(s, (0, 0, 0), (0.01, 0.02, 0.03))), (1, 6000, 2200, (10, 20, 30))


@case
def cylinder_seam():
    """One loop: up the seam and down it again."""
    s = Step()
    low, bottom = cap(s, 5, 0, False)
    high, top = cap(s, 5, 12, True)
    seam = s.edge((5, 0, 0), (5, 0, 12))
    side = s.face(s.cylinder(5), [low, seam, -high, -seam])
    return one(s, bottom, top, side), (1, 300 * PI, 170 * PI, (10, 10, 12))


@case
def cylinder_rings():
    """Two loops and no seam."""
    s = Step()
    low, bottom = cap(s, 5, 0, False)
    high, top = cap(s, 5, 12, True)
    side = s.face(s.cylinder(5), [low], [-high])
    return one(s, bottom, top, side), (1, 300 * PI, 170 * PI, (10, 10, 12))


@case
def cylinder_halves():
    """Two faces of half a turn each, as SolidWorks writes them."""
    s = Step()
    z = (0, 12)
    ends = [[(5, 0, h), (-5, 0, h)] for h in z]
    arcs = [[s.edge(a, b, s.circle(5, (0, 0, h))), s.edge(b, a, s.circle(5, (0, 0, h)))] for (a, b), h in zip(ends, z)]
    up = [s.edge(ends[0][k], ends[1][k]) for k in (0, 1)]
    surface = s.cylinder(5)
    faces = [
        s.face(surface, [arcs[0][0], up[1], -arcs[1][0], -up[0]]),
        s.face(surface, [arcs[0][1], up[0], -arcs[1][1], -up[1]]),
        s.face(s.plane((0, 0, 0), (0, 0, -1)), [-arcs[0][1], -arcs[0][0]]),
        s.face(s.plane((0, 0, 12)), arcs[1]),
    ]
    return one(s, *faces), (1, 300 * PI, 170 * PI, (10, 10, 12))


@case
def cone_cut():
    s = Step(degrees=True)
    low, bottom = cap(s, 6, 0, False)
    high, top = cap(s, 2, 4, True)
    side = s.face(s.cone(6, 45, (0, 0, 0), (0, 0, -1)), [low], [-high])
    slant = PI * 8 * math.hypot(4, 4)
    return one(s, bottom, top, side), (1, PI * 4 / 3 * (36 + 12 + 4), 40 * PI + slant, (12, 12, 4))


@case
def cone_tip():
    """To the tip, whose vertex is a loop of its own."""
    s = Step()
    low, bottom = cap(s, 3, 0, False)
    side = s.face(s.cone(3, math.atan(0.75), (0, 0, 0), (0, 0, -1)), [low], (0, 0, 4))
    return one(s, bottom, side), (1, 12 * PI, 24 * PI, (6, 6, 4))


@case
def cone_tip_seam():
    s = Step()
    low, bottom = cap(s, 3, 0, False)
    seam = s.edge((3, 0, 0), (0, 0, 4))
    side = s.face(s.cone(3, math.atan(0.75), (0, 0, 0), (0, 0, -1)), [low, seam, -seam])
    return one(s, bottom, side), (1, 12 * PI, 24 * PI, (6, 6, 4))


@case
def sphere_point():
    """A whole sphere, bounded by one point."""
    s = Step()
    return one(s, s.face(s.sphere(6), (0, 0, -6))), (1, 288 * PI, 144 * PI, (12, 12, 12))


@case
def sphere_seam():
    s = Step()
    seam = s.edge((0, 0, -6), (0, 0, 6), s.circle(6, (0, 0, 0), (0, -1, 0)))
    return one(s, s.face(s.sphere(6), [seam, -seam])), (1, 288 * PI, 144 * PI, (12, 12, 12))


@case
def sphere_octant():
    """Three quarter circles, one corner in a pole."""
    s = Step()
    x, y, z, o = (6, 0, 0), (0, 6, 0), (0, 0, 6), (0, 0, 0)
    arcs = [s.edge(x, y, s.circle(6)), s.edge(y, z, s.circle(6, o, (1, 0, 0), (0, 1, 0))), s.edge(z, x, s.circle(6, o, (0, 1, 0), (0, 0, 1)))]
    legs = [s.edge(o, p) for p in (x, y, z)]
    faces = [
        s.face(s.sphere(6), arcs),
        s.face(s.plane(o, (0, 0, -1)), [legs[1], -arcs[0], -legs[0]]),
        s.face(s.plane(o, (-1, 0, 0), (0, 1, 0)), [legs[2], -arcs[1], -legs[1]]),
        s.face(s.plane(o, (0, -1, 0)), [legs[0], -arcs[2], -legs[2]]),
    ]
    return one(s, *faces), (1, 36 * PI, 18 * PI + 27 * PI, (6, 6, 6))


@case
def sphere_drilled():
    """A sphere with a hole through it: 6 pi h^3 / 36, whatever its size."""
    s = Step()
    r, out = 5, 3
    up = 4
    rings = [s.edge((out, 0, z), (out, 0, z), s.circle(out, (0, 0, z))) for z in (-up, up)]
    faces = [
        s.face(s.sphere(r), [rings[0]], [-rings[1]]),
        s.face(s.cylinder(out), [-rings[0]], [rings[1]], same=False),
    ]
    area = 2 * PI * r * 2 * up + 2 * PI * out * 2 * up
    return one(s, *faces), (1, PI * (2 * up) ** 3 / 6, area, (10, 10, 8))


@case
def sphere_bitten():
    """A sphere cut flat at one side: its loop goes around no pole."""
    s = Step()
    ring = s.edge((3, 4, 0), (3, 4, 0), s.circle(4, (3, 0, 0), (1, 0, 0), (0, 1, 0)))
    faces = [s.face(s.sphere(5), [-ring]), s.face(s.plane((3, 0, 0), (1, 0, 0), (0, 1, 0)), [ring])]
    gone = PI * 4 * (15 - 2) / 3
    return one(s, *faces), (1, 500 * PI / 3 - gone, 100 * PI - 20 * PI + 16 * PI, (8, 10, 10))


@case
def lens():
    """Two caps that meet in a ring; each holds one pole of its sphere."""
    s = Step()
    ring = s.edge((4, 0, 0), (4, 0, 0), s.circle(4))
    faces = [s.face(s.sphere(5, (0, 0, -3)), [ring]), s.face(s.sphere(5, (0, 0, 3)), [-ring])]
    return one(s, *faces), (1, 2 * PI * 4 * 13 / 3, 40 * PI, (8, 8, 4))


@case
def torus_point():
    s = Step()
    return one(s, s.face(s.torus(8, 3), (11, 0, 0))), (1, 144 * PI**2, 96 * PI**2, (22, 22, 6))


@case
def torus_seams():
    s = Step()
    p = (11, 0, 0)
    around = s.edge(p, p, s.circle(11))
    through = s.edge(p, p, s.circle(3, (8, 0, 0), (0, -1, 0)))
    face = s.face(s.torus(8, 3), [around, through, -around, -through])
    return one(s, face), (1, 144 * PI**2, 96 * PI**2, (22, 22, 6))


@case
def elbow():
    """A quarter of a torus: its loops run around the tube."""
    s = Step()
    ends = [((11, 0, 0), (8, 0, 0), (0, -1, 0), (1, 0, 0)), ((0, 11, 0), (0, 8, 0), (1, 0, 0), (0, 1, 0))]
    rings = [s.edge(p, p, s.circle(3, c, z, x)) for p, c, z, x in ends]
    faces = [
        s.face(s.torus(8, 3), [-rings[0]], [rings[1]]),
        s.face(s.plane((8, 0, 0), (0, -1, 0)), [rings[0]]),
        s.face(s.plane((0, 8, 0), (-1, 0, 0), (0, 1, 0)), [-rings[1]]),
    ]
    return one(s, *faces), (1, 36 * PI**2, 24 * PI**2 + 18 * PI, (11, 11, 6))


@case
def rounded_disk():
    """A disk with a round rim: the outer half of a torus between planes."""
    s = Step()
    low, bottom = cap(s, 8, -3, False)
    high, top = cap(s, 8, 3, True)
    rim = s.face(s.torus(8, 3), [low], [-high])
    volume = 6 * PI * 64 + 8 * PI**2 * 9 + 36 * PI
    area = 128 * PI + 48 * PI**2 + 36 * PI
    return one(s, bottom, top, rim), (1, volume, area, (22, 22, 6))


@case
def torus_boss():
    """A ring with a boss, no seam: the ring's face is all outside of its loop."""
    s = Step()
    high = lambda y, z: math.sqrt((8 + math.sqrt(9 - z * z)) ** 2 - y * y)
    rim = lambda v: (high(math.cos(v), math.sin(v)), math.cos(v), math.sin(v))
    slope = lambda v: [(b - a) / 2e-5 for a, b in zip(rim(v - 1e-5), rim(v + 1e-5))]
    # Cubics that run along the meeting line of both, one for each 7.5 degrees.
    count, points = 48, [rim(0)]
    for k in range(count):
        a, b = 2 * PI * k / count, 2 * PI * ((k + 1) % count) / count
        third = 2 * PI / count / 3
        points.append([p + d * third for p, d in zip(rim(a), slope(a))])
        points.append([p - d * third for p, d in zip(rim(b), slope(b))])
        points.append(rim(b))
    points = [[round(c, 9) for c in p] for p in points]
    start = tuple(points[0])
    low = s.edge(start, start, s.spline(3, points, range(count + 1), [4] + [3] * (count - 1) + [4]))
    top = s.edge((13, 1, 0), (13, 1, 0), s.circle(1, (13, 0, 0), (1, 0, 0), (0, 1, 0)))
    faces = [
        s.face(s.torus(8, 3), [-low]),
        s.face(s.cylinder(1, (0, 0, 0), (1, 0, 0), (0, 1, 0)), [low], [-top]),
        s.face(s.plane((13, 0, 0), (1, 0, 0), (0, 1, 0)), [top]),
    ]
    # Over the round of the boss, in rings of equal width.
    fine, more, gone = 256, 0, 0
    for i in range(fine):
        for j in range(fine):
            r, v = (i + 0.5) / fine, 2 * PI * j / fine
            y, z = r * math.cos(v), r * math.sin(v)
            x = high(y, z)
            tube = math.sqrt(9 - z * z)
            steep = [-y / x, -(8 + tube) * z / (tube * x)]
            part = r * 2 * PI / fine / fine
            more += (13 - x) * part
            gone += math.hypot(1, *steep) * part
    side = sum(13 - rim(2 * PI * j / fine)[0] for j in range(fine)) * 2 * PI / fine
    return one(s, *faces), (1, 144 * PI**2 + more, 96 * PI**2 - gone + side + PI, (24, 22, 6))


@case
def apple():
    """The outside of a torus wider than its ring (degenerate)."""
    s = Step()
    major, minor = 3, 5
    axes = s.axes()
    surface = s.add(f"DEGENERATE_TOROIDAL_SURFACE('',#{axes},{n(major)},{n(minor)},.T.)")
    end = math.acos(-major / minor)
    # Pappus, over the part of the tube outside of the axis.
    area = 2 * PI * minor * (2 * major * end + 2 * minor * math.sin(end))
    f = lambda v: major * major * minor * math.sin(v) + major * minor * minor * (v + math.sin(v) * math.cos(v)) + minor**3 * (math.sin(v) - math.sin(v) ** 3 / 3)
    return one(s, s.face(surface, (0, 0, -4))), (1, 2 * PI * f(end), area, (16, 16, 10))


@case
def ellipse_post():
    """An ellipse drawn up: a surface of extrusion."""
    s = Step()
    curves = [s.ellipse(8, 3, (0, 0, z)) for z in (0, 10)]
    low, high = (s.edge((8, 0, z), (8, 0, z), c) for z, c in zip((0, 10), curves))
    surface = s.add(f"SURFACE_OF_LINEAR_EXTRUSION('',#{curves[0]},#{s.vector((0, 0, 1), 10)})")
    faces = [
        s.face(surface, [low], [-high]),
        s.face(s.plane((0, 0, 0), (0, 0, -1)), [-low]),
        s.face(s.plane((0, 0, 10)), [high]),
    ]
    around = sum(math.hypot(8 * math.sin(v), 3 * math.cos(v)) for v in (2 * PI * k / 4096 for k in range(4096))) * 2 * PI / 4096
    return one(s, *faces), (1, 240 * PI, 48 * PI + 10 * around, (16, 6, 10))


@case
def spheroid():
    """Half an ellipse turned about its axis: poles at both ends."""
    s = Step()
    whole = s.ellipse(9, 4, (0, 0, 0), (0, 1, 0), (0, 0, 1))
    ends = [s.point((0, 0, 9)), s.point((0, 0, -9))]
    half = s.add(f"TRIMMED_CURVE('',#{whole},(#{ends[0]},PARAMETER_VALUE(0.)),(#{ends[1]},PARAMETER_VALUE({n(PI)})),.T.,.CARTESIAN.)")
    axis = s.add(f"AXIS1_PLACEMENT('',#{s.point((0, 0, 0))},#{s.direction((0, 0, 1))})")
    surface = s.add(f"SURFACE_OF_REVOLUTION('',#{half},#{axis})")
    seam = s.edge((0, 0, 9), (0, 0, -9), whole)
    e = math.sqrt(1 - 16 / 81)
    area = 2 * PI * 16 * (1 + 9 / (4 * e) * math.asin(e))
    return one(s, s.face(surface, [seam, -seam])), (1, 4 / 3 * PI * 16 * 9, area, (8, 8, 18))


HALF = math.sqrt(0.5)
RING = [(1, 0, 1), (1, 1, HALF), (0, 1, 1), (-1, 1, HALF), (-1, 0, 1), (-1, -1, HALF), (0, -1, 1), (1, -1, HALF), (1, 0, 1)]
ARC = [(0, -1, 1), (1, -1, HALF), (1, 0, 1), (1, 1, HALF), (0, 1, 1)]


def spline_sphere(s, r):
    rows = [[(r * x * o, r * y * o, r * z) for o, z, _ in ARC] for x, y, _ in RING]
    weights = [[w * v for _, _, v in ARC] for _, _, w in RING]
    return s.net((2, 2), rows, ((0, 1, 2, 3, 4), (0, 0.5, 1)), ((3, 2, 2, 2, 3), (3, 2, 3)), weights)


@case
def sphere_spline():
    """The same sphere as a rational spline, closed and with two poles."""
    s = Step()
    seam = s.edge((0, 0, -6), (0, 0, 6), s.circle(6, (0, 0, 0), (0, -1, 0)))
    return one(s, s.face(spline_sphere(s, 6), [seam, -seam])), (1, 288 * PI, 144 * PI, (12, 12, 12))


@case
def sphere_offset():
    """Beside a spline sphere of 4 by 2."""
    s = Step()
    surface = s.add(f"OFFSET_SURFACE('',#{spline_sphere(s, 4)},2.,.F.)")
    seam = s.edge((0, 0, -6), (0, 0, 6), s.circle(6, (0, 0, 0), (0, -1, 0)))
    return one(s, s.face(surface, [seam, -seam])), (1, 288 * PI, 144 * PI, (12, 12, 12))


def patch_over(s, rows, degrees, knots, times, weights=None):
    """A block from z = 0 with a spline on top whose sides stand upright."""
    surface = s.net(degrees, rows, knots, times, weights)
    corners = [rows[0][0], rows[-1][0], rows[-1][-1], rows[0][-1]]
    sides = [
        ([row[0] for row in rows], 0),
        (rows[-1], 1),
        ([row[-1] for row in rows][::-1], 0),
        (rows[0][::-1], 1),
    ]
    rims = []
    for k, (points, way) in enumerate(sides):
        turned = k > 1
        row, often = knots[way], times[way]
        if turned:
            row, often = [row[0] + row[-1] - v for v in reversed(row)], often[::-1]
        rims.append(s.edge(corners[k], corners[(k + 1) % 4], s.spline(degrees[way], points, row, often)))
    feet = [(x, y, 0) for x, y, _ in corners]
    floor = [s.edge(feet[k], feet[(k + 1) % 4]) for k in range(4)]
    posts = [s.edge(feet[k], corners[k]) for k in range(4)]
    faces = [s.face(surface, rims)]
    for k in range(4):
        (ax, ay, _), (bx, by, _) = feet[k], feet[(k + 1) % 4]
        size = math.hypot(bx - ax, by - ay)
        along = ((bx - ax) / size, (by - ay) / size, 0)
        faces.append(s.face(s.plane(feet[k], (along[1], -along[0], 0), along), [floor[k], posts[(k + 1) % 4], -rims[k], -posts[k]]))
    faces.append(s.face(s.plane((0, 0, 0), (0, 0, -1)), [-e for e in reversed(floor)]))
    return faces


@case
def pillow():
    """A Bezier patch over a rectangle: its mean height is that of its net."""
    s = Step()
    heights = [[5, 7, 4, 6], [6, 12, 9, 5], [3, 9, 14, 7], [6, 5, 8, 5]]
    rows = [[(4 * i, 5 * j, heights[i][j]) for j in range(4)] for i in range(4)]
    faces = patch_over(s, rows, (3, 3), ((0, 1), (0, 1)), ((4, 4), (4, 4)))
    mean = sum(map(sum, heights)) / 16
    return one(s, *faces), (1, 12 * 15 * mean, None, None)


@case
def ruled_twist():
    """A square column whose top is turned by 40 degrees: four ruled sides."""
    s = Step()
    turn = math.radians(40)
    square = [(5, 5), (-5, 5), (-5, -5), (5, -5)]
    low = [(x, y, 0) for x, y in square]
    high = [(x * math.cos(turn) - y * math.sin(turn), x * math.sin(turn) + y * math.cos(turn), 20) for x, y in square]
    bottom = [s.edge(low[k], low[(k + 1) % 4]) for k in range(4)]
    top = [s.edge(high[k], high[(k + 1) % 4]) for k in range(4)]
    posts = [s.edge(low[k], high[k]) for k in range(4)]
    faces = [
        s.face(s.net((1, 1), [[low[k], high[k]], [low[(k + 1) % 4], high[(k + 1) % 4]]], ((0, 1), (0, 1)), ((2, 2), (2, 2))), [bottom[k], posts[(k + 1) % 4], -top[k], -posts[k]])
        for k in range(4)
    ]
    faces.append(s.face(s.plane((0, 0, 0), (0, 0, -1)), [-e for e in reversed(bottom)]))
    faces.append(s.face(s.plane((0, 0, 20)), top))
    return one(s, *faces), (1, 2000 * (1 - (1 - math.cos(turn)) / 3), None, None)


@case
def lofted():
    """From a circle to an ellipse: a rational spline closed around."""
    s = Step()
    (a, b), (c, d), h = (5, 5), (9, 3), 14
    rows = [[(a * x, b * y, 0), (c * x, d * y, h)] for x, y, _ in RING]
    knots, times = (0, 1, 2, 3, 4), (3, 2, 2, 2, 3)
    weights = [w for _, _, w in RING]
    surface = s.net((2, 1), rows, (knots, (0, 1)), (times, (2, 2)), [[w, w] for w in weights])
    low = s.edge(rows[0][0], rows[0][0], s.spline(2, [row[0] for row in rows], knots, times, weights))
    high = s.edge(rows[0][1], rows[0][1], s.spline(2, [row[1] for row in rows], knots, times, weights))
    faces = [
        s.face(surface, [low], [-high]),
        s.face(s.plane((0, 0, 0), (0, 0, -1)), [-low]),
        s.face(s.plane((0, 0, h)), [high]),
    ]
    volume = PI * h * (a * b / 3 + (a * d + c * b) / 6 + c * d / 3)
    return one(s, *faces), (1, volume, None, (18, 10, 14))


@case
def window():
    """A tube with a window across where its angles start: a hole in each of
    its walls that lies over the seam."""
    s = Step()
    inner, outer, h, (z0, z1), half = 6, 8, 20, (7, 13), math.radians(25)
    at = lambda r, v, z: (r * math.cos(v), r * math.sin(v), z)
    faces, rims, frames = [], {}, {}
    for r in (inner, outer):
        rims[r] = [s.edge((-r, 0, z), (-r, 0, z), s.circle(r, (0, 0, z), (0, 0, 1), (-1, 0, 0))) for z in (0, h)]
        frames[r] = [
            s.edge(at(r, -half, z0), at(r, half, z0), s.circle(r, (0, 0, z0))),
            s.edge(at(r, half, z0), at(r, half, z1)),
            s.edge(at(r, -half, z1), at(r, half, z1), s.circle(r, (0, 0, z1))),
            s.edge(at(r, -half, z0), at(r, -half, z1)),
        ]
    a, b, c, d = frames[outer]
    faces.append(s.face(s.cylinder(outer), [rims[outer][0]], [-rims[outer][1]], [d, c, -b, -a]))
    i, j, k, l = frames[inner]
    faces.append(s.face(s.cylinder(inner), [-rims[inner][0]], [rims[inner][1]], [i, j, -k, -l], same=False))
    faces.append(s.face(s.plane((0, 0, 0), (0, 0, -1)), [-rims[outer][0]], [rims[inner][0]]))
    faces.append(s.face(s.plane((0, 0, h)), [rims[outer][1]], [-rims[inner][1]]))
    across = {(v, z): s.edge(at(inner, v, z), at(outer, v, z)) for v in (-half, half) for z in (z0, z1)}
    faces.append(s.face(s.plane((0, 0, z0)), [across[-half, z0], a, -across[half, z0], -i]))
    faces.append(s.face(s.plane((0, 0, z1), (0, 0, -1)), [k, across[half, z1], -c, -across[-half, z1]]))
    for v, side in ((-half, 1), (half, -1)):
        up = {-half: (l, d), half: (j, b)}[v]
        normal = (-math.sin(v) * side, math.cos(v) * side, 0)
        loop = [up[0], across[v, z1], -up[1], -across[v, z0]]
        faces.append(s.face(s.plane((0, 0, 0), normal, at(1, v, 0)), loop if side > 0 else [-e for e in reversed(loop)]))
    ring = outer**2 - inner**2
    volume = PI * ring * h - half * ring * (z1 - z0)
    area = 2 * PI * (inner + outer) * h + 2 * PI * ring - 2 * half * (inner + outer) * (z1 - z0) + 2 * half * ring + 2 * (outer - inner) * (z1 - z0)
    return one(s, *faces), (1, volume, area, (16, 16, 20))


@case
def bracket():
    """An angle with a fillet inside, a round outside and four holes."""
    s = Step()
    thick, long, high, wide, small, large = 4, 40, 30, 25, 3, 7
    # The profile lies in x and y and is drawn along z; the holes of one leg
    # go through along z of another drawing, so only one leg has them here.
    outline = [(large, 0), (long, 0), (long, thick), (thick + small, thick), (thick, thick + small), (thick, high), (0, high), (0, large)]
    arcs = {3: ((thick + small, thick + small), small, False), 7: ((large, large), large, True)}
    faces = prism(s, outline, 0, wide, arcs=arcs)
    area = long * thick + (high - thick) * thick + (1 - PI / 4) * small**2 - (1 - PI / 4) * large**2
    # Holes across the long leg, along y.
    gone = 0
    walls = 0
    lower, upper = [], []
    for x, z, r in ((16, 6, 2), (16, 19, 2), (32, 6, 2.5), (32, 19, 2.5)):
        rings = [s.edge((x + r, y, z), (x + r, y, z), s.circle(r, (x, y, z), (0, 1, 0))) for y in (0, thick)]
        faces.append(s.face(s.cylinder(r, (x, 0, z), (0, 1, 0)), [-rings[0]], [rings[1]], same=False))
        lower.append(rings[0])
        upper.append(-rings[1])
        gone += PI * r * r * thick
        walls += 2 * PI * r * thick - 2 * PI * r * r
    # The two faces of the leg get the loops of the holes.
    for face, rings in ((faces[0], lower), (faces[2], upper)):
        bounds = [s.add(f"FACE_BOUND('',#{s.loop(ring)},.T.)") for ring in rings]
        head, rest = s.rows[face - 1].split("(#", 1)
        first, rest = rest.split(")", 1)
        s.rows[face - 1] = f"{head}(#{first},{refs(bounds)[1:-1]}){rest}"
    around = (long - large) + thick + (long - thick - small) + PI / 2 * small + (high - thick - small) + thick + (high - large) + PI / 2 * large
    return one(s, *faces), (1, area * wide - gone, 2 * area + around * wide + walls, (long, high, wide))


@case
def countersunk():
    """A plate with a countersunk hole: a cone between two rings, inside."""
    s = Step()
    faces = prism(s, [(-10, -10), (10, -10), (10, 10), (-10, 10)], 0, 6)
    rings = [s.edge((r, 0, z), (r, 0, z), s.circle(r, (0, 0, z))) for r, z in ((2, 0), (2, 4), (4, 6))]
    faces.append(s.face(s.cylinder(2), [-rings[0]], [rings[1]], same=False))
    faces.append(s.face(s.cone(2, PI / 4, (0, 0, 4)), [-rings[1]], [rings[2]], same=False))
    for face, ring in ((faces[4], rings[0]), (faces[5], -rings[2])):
        bound = s.add(f"FACE_BOUND('',#{s.loop(ring)},.T.)")
        s.rows[face - 1] = s.rows[face - 1].replace("),#", f",#{bound}),#", 1)
    volume = 2400 - PI * 4 * 4 - PI * 2 / 3 * (4 + 8 + 16)
    area = 800 + 480 - 4 * PI - 16 * PI + 16 * PI + PI * 6 * math.sqrt(8)
    return one(s, *faces), (1, volume, area, (20, 20, 6))


@case
def hollow():
    """A block with a ball of air in it."""
    s = Step()
    outer = s.shell(box(s, (0, 0, 0), (20, 20, 20)))
    inner = turned_inside_out(s, [s.face(s.sphere(5, (10, 10, 10)), (10, 10, 5))])
    solid = s.add(f"BREP_WITH_VOIDS('',#{outer},(#{inner}))")
    s.product("hollow", [solid])
    return s, (1, 8000 - 500 * PI / 3, 2400 + 100 * PI, (20, 20, 20))


@case
def facets():
    """A corner of a cube of flat faces that name only their points."""
    s = Step()
    p = [s.point(c) for c in ((0, 0, 0), (6, 0, 0), (0, 6, 0), (0, 0, 6))]
    faces = []
    for three in ((0, 2, 1), (0, 1, 3), (0, 3, 2), (1, 2, 3)):
        loop = s.add(f"POLY_LOOP('',{refs(p[k] for k in three)})")
        faces.append(s.add(f"FACE('',(#{s.add(f'FACE_OUTER_BOUND({q}{q},#{loop},.T.)')}))"))
    s.product("facets", [s.add(f"FACETED_BREP('',#{s.shell(faces)})")], kind="FACETED_BREP_SHAPE_REPRESENTATION")
    return s, (1, 36, 54 + 18 * math.sqrt(3), (6, 6, 6))


@case
def loose_edges():
    """Every face with edges of its own: nothing in the file joins them."""
    s = Step()
    faces = []
    vertices = 0
    for axis in range(3):
        for side in (0, 1):
            u, v = [0, 0, 0], [0, 0, 0]
            u[(axis + 1) % 3], v[(axis + 2) % 3] = 8, 8
            at = [0, 0, 0]
            at[axis] = 8 * side
            corners = [at, [a + b for a, b in zip(at, u)], [a + b + c for a, b, c in zip(at, u, v)], [a + b for a, b in zip(at, v)]]
            if not side:
                corners.reverse()
            points = []
            for corner in corners:
                point = s.add(f"CARTESIAN_POINT('',({','.join(map(n, corner))}))")
                points.append(s.add(f"VERTEX_POINT('',#{point})"))
                vertices += 1
            edges = [s.add(f"EDGE_CURVE('',#{points[k]},#{points[(k + 1) % 4]},#{s.line(corners[k], corners[(k + 1) % 4])},.T.)") for k in range(4)]
            normal = [0, 0, 0]
            normal[axis] = 1 if side else -1
            faces.append(s.face(s.plane(at, normal, [c / 8 for c in u]), edges))
    return one(s, *faces), (1, 512, 384, (8, 8, 8))


@case
def two_solids():
    """Two solids in one product: a compound."""
    s = Step()
    s.product("pair", [s.solid(*box(s, (0, 0, 0), (5, 5, 5)), name="left"), s.solid(*box(s, (10, 0, 0), (16, 5, 5)), name="right")])
    return s, (1, 275, 320, (16, 5, 5))


@case
def assembly():
    """A plate with two pins, one of them on its side, and names in more
    than one alphabet."""
    s = Step()
    plate = s.product("plate", [s.solid(*box(s, (0, 0, 0), (30, 10, 4)))])
    low, bottom = cap(s, 2, 0, False)
    high, top = cap(s, 2, 9, True)
    pin = s.product("Zapfen \\X2\\00E4963F\\X0\\", [s.solid(bottom, top, s.face(s.cylinder(2), [low], [-high]))])
    whole = s.product("whole", [], kind="SHAPE_REPRESENTATION")
    s.place(whole, plate, "p1")
    s.place(whole, pin, "p2", at=(5, 5, 4))
    s.place(whole, pin, "p3", at=(15, 5, 6), z=(1, 0, 0), x=(0, 1, 0))
    return s, (3, 1200 + 72 * PI, 920 + 2 * 44 * PI, (30, 10, 13))


@case
def assembly_mixed():
    """A part in inches in a group in an assembly in millimetres."""
    s = Step()
    inch = s.units("inch")
    part = s.product("inch part", [s.solid(*box(s, (0, 0, 0), (1, 1, 1)))], context=inch)
    group = s.product("group", [], kind="SHAPE_REPRESENTATION")
    whole = s.product("whole", [], kind="SHAPE_REPRESENTATION")
    s.place(group, part, "a", at=(100, 0, 0))
    s.place(group, part, "b", at=(0, 0, 0))
    s.place(whole, group, "g", at=(0, 0, 50), z=(0, 0, 1), x=(0, 1, 0))
    return s, (2, 2 * 25.4**3, 12 * 25.4**2, (25.4, 125.4, 25.4))


@case
def mapped():
    """A shape placed by a mapped item instead of a product."""
    s = Step()
    solid = s.solid(*box(s, (0, 0, 0), (4, 4, 4)))
    origin = s.axes()
    shape = s.add(f"ADVANCED_BREP_SHAPE_REPRESENTATION('',(#{origin},#{solid}),#{s.context})")
    source = s.add(f"REPRESENTATION_MAP(#{origin},#{shape})")
    items = [s.add(f"MAPPED_ITEM('',#{source},#{s.axes((x, 0, 0))})") for x in (0, 10)]
    s.product("mapped", items, kind="SHAPE_REPRESENTATION")
    return s, (1, 128, 192, (14, 4, 4))


@case
def tessellated():
    """Triangles ready made (AP242)."""
    s = Step(schema="AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF { 1 0 10303 442 1 1 4 }")
    points = [(x, y, z) for z in (0, 3) for y in (0, 3) for x in (0, 3)]
    held = s.add(f"COORDINATES_LIST('',8,({','.join('(' + ','.join(map(n, p)) + ')' for p in points)}))")
    # Two caps as triangles, the sides as one strip around.
    caps = s.add(f"TRIANGULATED_FACE('',#{held},8,$,$,(),((1,3,2),(2,3,4),(5,6,7),(6,8,7)))".replace("$,$", "(),$"))
    strip = s.add(f"COMPLEX_TRIANGULATED_FACE('',#{held},8,(),$,(),((5,1,6,2,8,4,7,3,5,1)),())")
    s.product("ready", [s.add(f"TESSELLATED_SOLID('',(#{caps},#{strip}),$)")], kind="TESSELLATED_SHAPE_REPRESENTATION")
    return s, (1, 27, 54, (3, 3, 3))


def files():
    rows = ["# name\tbodies\tvolume\tarea\tsize"]
    found = {}
    for name, make in CASES.items():
        s, (bodies, volume, area, size) = make()
        found[name + ".step"] = s.text(name)
        size = "-" if size is None else " ".join(f"{c:.6g}" for c in size)
        rows.append(f"{name}\t{bodies}\t{volume:.9g}\t{'-' if area is None else format(area, '.9g')}\t{size}")
    found["expected.tsv"] = "\n".join(rows) + "\n"
    return found


def main():
    arguments = sys.argv[1:]
    check = "--check" in arguments
    arguments = [a for a in arguments if a != "--check"]
    here = os.path.dirname(os.path.abspath(__file__))
    folder = arguments[0] if arguments else os.path.join(here, "..", "crates", "edge-step", "tests", "files")
    os.makedirs(folder, exist_ok=True)
    wrong = []
    for name, text in files().items():
        path = os.path.join(folder, name)
        if check:
            with open(path, encoding="utf-8", newline="") as held:
                if held.read() != text:
                    wrong.append(name)
        else:
            with open(path, "w", encoding="utf-8", newline="") as held:
                held.write(text)
    if wrong:
        sys.exit("not what this writes: " + ", ".join(wrong))


if __name__ == "__main__":
    main()
