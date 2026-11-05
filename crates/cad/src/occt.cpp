// A STEP file read with OpenCASCADE's XCAF reader: its assembly tree (occurrences with their
// names and frames) and each part once, with its faces, edges and vertices as STEP's geometry
// has them and a mesh whose vertices name their face. Lengths in millimetres.

#include "openspindle-cad/include/occt.h"
#include "openspindle-cad/src/occt.rs.h"

#include <BRepAdaptor_Curve.hxx>
#include <BRepAdaptor_Surface.hxx>
#include <BRepGProp.hxx>
#include <BRepGProp_Face.hxx>
#include <BRepLib_ToolTriangulatedShape.hxx>
#include <BRepMesh_IncrementalMesh.hxx>
#include <BRepTools.hxx>
#include <BRep_Tool.hxx>
#include <GCPnts_TangentialDeflection.hxx>
#include <GProp_GProps.hxx>
#include <Poly_PolygonOnTriangulation.hxx>
#include <Poly_Triangulation.hxx>
#include <Quantity_Color.hxx>
#include <STEPCAFControl_Reader.hxx>
#include <Standard_Failure.hxx>
#include <TDF_Label.hxx>
#include <TDF_LabelIntegerMap.hxx>
#include <TDF_LabelSequence.hxx>
#include <TDataStd_Name.hxx>
#include <TDocStd_Document.hxx>
#include <TopExp.hxx>
#include <TopExp_Explorer.hxx>
#include <TopLoc_Location.hxx>
#include <TopTools_IndexedDataMapOfShapeListOfShape.hxx>
#include <TopTools_IndexedMapOfShape.hxx>
#include <TopTools_ListIteratorOfListOfShape.hxx>
#include <TopoDS.hxx>
#include <XCAFApp_Application.hxx>
#include <XCAFDoc_ColorTool.hxx>
#include <XCAFDoc_DocumentTool.hxx>
#include <XCAFDoc_ShapeTool.hxx>
#include <gp_Cone.hxx>
#include <gp_Cylinder.hxx>
#include <gp_Pln.hxx>
#include <gp_Sphere.hxx>
#include <gp_Torus.hxx>

#include <array>
#include <sstream>
#include <stdexcept>
#include <string>

namespace openspindle {

namespace {

// OpenCASCADE's type registry must outlive every static that holds a type (StepAP214_Protocol's
// table, say), so it is made first: statics are destroyed in the reverse order they were made.
// Its own Standard_Type.cxx does this, but linked statically, after the toolkits that use it, it
// comes too late; this file is linked before them.
const Handle(Standard_Type) REGISTRY_FIRST = STANDARD_TYPE(Standard_Transient);

std::array<double, 3> xyz(const gp_XYZ& v) { return {v.X(), v.Y(), v.Z()}; }

std::string utf8(const TDF_Label& label) {
    Handle(TDataStd_Name) name;
    if (!label.FindAttribute(TDataStd_Name::GetID(), name)) return std::string();
    const TCollection_ExtendedString& text = name->Get();
    std::string out(text.LengthOfCString() + 1, '\0');
    char* buffer = out.data();
    const int length = text.ToUTF8CString(buffer);
    out.resize(length);
    return out;
}

// A point of `face` at the middle of its parameter range, and its normal out of the material.
bool middle(const TopoDS_Face& face, gp_Pnt& point, gp_Vec& normal) {
    double u0, u1, v0, v1;
    BRepTools::UVBounds(face, u0, u1, v0, v1);
    BRepGProp_Face prop(face);
    prop.Normal((u0 + u1) / 2, (v0 + v1) / 2, point, normal);
    if (normal.Magnitude() < 1e-12) return false;
    normal.Normalize();
    return true;
}

FaceInfo face_info(const TopoDS_Face& face, uint32_t solid) {
    FaceInfo info{};
    info.kind = 5;
    info.solid = solid;
    GProp_GProps props;
    BRepGProp::SurfaceProperties(face, props);
    info.area = props.Mass();
    info.centroid = xyz(props.CentreOfMass().XYZ());
    gp_Pnt at;
    gp_Vec normal;
    const bool has_normal = middle(face, at, normal);
    if (has_normal) info.normal = xyz(normal.XYZ());
    BRepAdaptor_Surface surface(face, true);
    switch (surface.GetType()) {
    case GeomAbs_Plane: {
        if (!has_normal) break;
        const gp_Pln plane = surface.Plane();
        info.kind = 0;
        info.location = xyz(plane.Location().XYZ());
        info.axis = xyz(normal.XYZ());
        break;
    }
    case GeomAbs_Cylinder: {
        const gp_Cylinder cylinder = surface.Cylinder();
        info.kind = 1;
        info.location = xyz(cylinder.Location().XYZ());
        info.axis = xyz(cylinder.Axis().Direction().XYZ());
        info.radius = cylinder.Radius();
        if (has_normal) {
            const gp_XYZ axis = cylinder.Axis().Direction().XYZ();
            gp_XYZ radial = at.XYZ() - cylinder.Location().XYZ();
            radial -= axis * radial.Dot(axis);
            // The normal out of the material points to the axis on a hole.
            info.material_outside = normal.XYZ().Dot(radial) < 0;
        }
        break;
    }
    case GeomAbs_Cone: {
        const gp_Cone cone = surface.Cone();
        info.kind = 2;
        info.location = xyz(cone.Location().XYZ());
        info.axis = xyz(cone.Axis().Direction().XYZ());
        info.radius = cone.RefRadius();
        info.angle = cone.SemiAngle();
        break;
    }
    case GeomAbs_Sphere: {
        const gp_Sphere sphere = surface.Sphere();
        info.kind = 3;
        info.location = xyz(sphere.Location().XYZ());
        info.axis = xyz(sphere.Position().Direction().XYZ());
        info.radius = sphere.Radius();
        break;
    }
    case GeomAbs_Torus: {
        const gp_Torus torus = surface.Torus();
        info.kind = 4;
        info.location = xyz(torus.Location().XYZ());
        info.axis = xyz(torus.Axis().Direction().XYZ());
        info.radius = torus.MajorRadius();
        info.minor = torus.MinorRadius();
        break;
    }
    default:
        break;
    }
    return info;
}

EdgeInfo edge_info(const TopoDS_Edge& edge) {
    EdgeInfo info{};
    info.kind = 2;
    if (BRep_Tool::Degenerated(edge)) return info;
    BRepAdaptor_Curve curve(edge);
    switch (curve.GetType()) {
    case GeomAbs_Line:
        info.kind = 0;
        break;
    case GeomAbs_Circle: {
        const gp_Circ circle = curve.Circle();
        info.kind = 1;
        info.location = xyz(circle.Location().XYZ());
        info.axis = xyz(circle.Axis().Direction().XYZ());
        info.radius = circle.Radius();
        break;
    }
    default:
        break;
    }
    return info;
}

// The colour the file paints `shape` in, as a surface; false for none.
bool color_of(const Handle(XCAFDoc_ColorTool)& colors, const TopoDS_Shape& shape, Quantity_Color& color) {
    return colors->GetColor(shape, XCAFDoc_ColorSurf, color) || colors->GetColor(shape, XCAFDoc_ColorGen, color);
}

Component component(const TDF_Label& label, const Handle(XCAFDoc_ColorTool)& colors, double deflection,
                    double angle) {
    Component out;
    out.name = rust::String(utf8(label));
    TopoDS_Shape shape = XCAFDoc_ShapeTool::GetShape(label);
    TopTools_IndexedMapOfShape faces, edges, vertices;
    TopExp::MapShapes(shape, TopAbs_FACE, faces);
    TopExp::MapShapes(shape, TopAbs_EDGE, edges);
    TopExp::MapShapes(shape, TopAbs_VERTEX, vertices);
    // Each face's solid, by the solids' order; a face of no solid (a shell model) is of solid 0.
    std::vector<uint32_t> solid_of(faces.Extent(), 0);
    uint32_t solid = 0;
    for (TopExp_Explorer solids(shape, TopAbs_SOLID); solids.More(); solids.Next(), solid++) {
        for (TopExp_Explorer of(solids.Current(), TopAbs_FACE); of.More(); of.Next()) {
            const int index = faces.FindIndex(of.Current());
            if (index > 0) solid_of[index - 1] = solid;
        }
    }
    // The part's own colour: on its label (as XCAF keeps a product's), else on its shape.
    Quantity_Color part_color;
    const bool part_painted = colors->GetColor(label, XCAFDoc_ColorSurf, part_color) ||
                              colors->GetColor(label, XCAFDoc_ColorGen, part_color) ||
                              color_of(colors, shape, part_color);
    for (int i = 1; i <= faces.Extent(); i++) {
        const TopoDS_Face& face = TopoDS::Face(faces(i));
        FaceInfo info = face_info(face, solid_of[i - 1]);
        TopTools_IndexedMapOfShape bounds;
        TopExp::MapShapes(face, TopAbs_EDGE, bounds);
        for (int e = 1; e <= bounds.Extent(); e++) {
            const int index = edges.FindIndex(bounds(e));
            if (index > 0) info.edges.push_back(static_cast<uint32_t>(index - 1));
        }
        out.faces.push_back(std::move(info));
        Quantity_Color color = part_color;
        if (color_of(colors, face, color) || part_painted) {
            double r, g, b;
            color.Values(r, g, b, Quantity_TOC_RGB);
            out.face_colors.push_back(static_cast<float>(r));
            out.face_colors.push_back(static_cast<float>(g));
            out.face_colors.push_back(static_cast<float>(b));
        } else {
            out.face_colors.push_back(-1.0f);
            out.face_colors.push_back(-1.0f);
            out.face_colors.push_back(-1.0f);
        }
    }
    TopTools_IndexedDataMapOfShapeListOfShape faces_of;
    TopExp::MapShapesAndAncestors(shape, TopAbs_EDGE, TopAbs_FACE, faces_of);
    for (int i = 1; i <= edges.Extent(); i++) {
        const TopoDS_Edge& edge = TopoDS::Edge(edges(i));
        EdgeInfo info = edge_info(edge);
        const int first = vertices.FindIndex(TopExp::FirstVertex(edge));
        const int last = vertices.FindIndex(TopExp::LastVertex(edge));
        info.first = first > 0 ? static_cast<uint32_t>(first - 1) : 0;
        info.last = last > 0 ? static_cast<uint32_t>(last - 1) : info.first;
        const int at = faces_of.FindIndex(edge);
        if (at > 0) {
            for (const TopoDS_Shape& bounded : faces_of(at)) {
                const int index = faces.FindIndex(bounded);
                if (index > 0) info.faces.push_back(static_cast<uint32_t>(index - 1));
            }
        }
        out.edges.push_back(std::move(info));
    }
    for (int i = 1; i <= vertices.Extent(); i++) {
        const gp_Pnt point = BRep_Tool::Pnt(TopoDS::Vertex(vertices(i)));
        out.vertices.push_back(point.X());
        out.vertices.push_back(point.Y());
        out.vertices.push_back(point.Z());
    }
    BRepMesh_IncrementalMesh mesh(shape, deflection, false, angle, true);
    for (int i = 1; i <= faces.Extent(); i++) {
        const TopoDS_Face& face = TopoDS::Face(faces(i));
        TopLoc_Location location;
        Handle(Poly_Triangulation) triangles = BRep_Tool::Triangulation(face, location);
        if (triangles.IsNull()) continue;
        if (!triangles->HasNormals()) BRepLib_ToolTriangulatedShape::ComputeNormals(face, triangles);
        const gp_Trsf frame = location.Transformation();
        const bool reversed = face.Orientation() == TopAbs_REVERSED;
        const uint32_t base = static_cast<uint32_t>(out.positions.size() / 3);
        for (int n = 1; n <= triangles->NbNodes(); n++) {
            const gp_Pnt point = triangles->Node(n).Transformed(frame);
            gp_Dir normal = triangles->Normal(n).Transformed(frame);
            if (reversed) normal.Reverse();
            out.positions.push_back(point.X());
            out.positions.push_back(point.Y());
            out.positions.push_back(point.Z());
            out.normals.push_back(normal.X());
            out.normals.push_back(normal.Y());
            out.normals.push_back(normal.Z());
            out.vertex_faces.push_back(static_cast<uint32_t>(i - 1));
        }
        for (int t = 1; t <= triangles->NbTriangles(); t++) {
            int a, b, c;
            triangles->Triangle(t).Get(a, b, c);
            if (reversed) std::swap(b, c);
            out.indices.push_back(base + static_cast<uint32_t>(a - 1));
            out.indices.push_back(base + static_cast<uint32_t>(b - 1));
            out.indices.push_back(base + static_cast<uint32_t>(c - 1));
        }
    }
    // Each edge as a polyline: the mesh's own nodes along it (so it lies on the faces' triangles),
    // else its curve sampled to the same deflection; none for a degenerate edge.
    for (int i = 1; i <= edges.Extent(); i++) {
        const TopoDS_Edge& edge = TopoDS::Edge(edges(i));
        bool drawn = BRep_Tool::Degenerated(edge);
        const int at = faces_of.FindIndex(edge);
        const TopTools_ListOfShape none;
        const TopTools_ListOfShape& bounded = at > 0 ? faces_of(at) : none;
        for (TopTools_ListIteratorOfListOfShape of(bounded); !drawn && of.More(); of.Next()) {
            TopLoc_Location location;
            const TopoDS_Face& face = TopoDS::Face(of.Value());
            Handle(Poly_Triangulation) triangles = BRep_Tool::Triangulation(face, location);
            if (triangles.IsNull()) continue;
            Handle(Poly_PolygonOnTriangulation) line = BRep_Tool::PolygonOnTriangulation(edge, triangles, location);
            if (line.IsNull()) continue;
            const gp_Trsf frame = location.Transformation();
            for (int n = 1; n <= line->NbNodes(); n++) {
                const gp_Pnt point = triangles->Node(line->Node(n)).Transformed(frame);
                out.edge_points.push_back(point.X());
                out.edge_points.push_back(point.Y());
                out.edge_points.push_back(point.Z());
            }
            drawn = true;
        }
        if (!drawn) {
            BRepAdaptor_Curve curve(edge);
            GCPnts_TangentialDeflection samples(curve, angle, deflection);
            for (int n = 1; n <= samples.NbPoints(); n++) {
                const gp_Pnt point = samples.Value(n);
                out.edge_points.push_back(point.X());
                out.edge_points.push_back(point.Y());
                out.edge_points.push_back(point.Z());
            }
        }
        out.edge_ends.push_back(static_cast<uint32_t>(out.edge_points.size() / 3));
    }
    return out;
}

std::array<double, 12> matrix(const TopLoc_Location& location) {
    const gp_Trsf frame = location.Transformation();
    std::array<double, 12> out{};
    for (int row = 1; row <= 3; row++) {
        for (int column = 1; column <= 4; column++) {
            out[(row - 1) * 4 + (column - 1)] = frame.Value(row, column);
        }
    }
    return out;
}

struct Walk {
    Handle(XCAFDoc_ShapeTool) shapes;
    Handle(XCAFDoc_ColorTool) colors;
    double deflection;
    double angle;
    TDF_LabelIntegerMap parts;
    StepRead out;

    int32_t part(const TDF_Label& label) {
        if (parts.IsBound(label)) return parts.Find(label);
        const int32_t index = static_cast<int32_t>(out.components.size());
        out.components.push_back(component(label, colors, deflection, angle));
        parts.Bind(label, index);
        return index;
    }

    // The occurrence `label` (a shape, or a reference to one placed by `location`) under `parent`,
    // named as its product is (STEP's `product.name`; XCAF names an unnamed occurrence "=>[…]").
    void node(const TDF_Label& label, int32_t parent, const TopLoc_Location& location) {
        TDF_Label shape = label;
        TDF_Label referred;
        if (XCAFDoc_ShapeTool::IsReference(label) && XCAFDoc_ShapeTool::GetReferredShape(label, referred)) {
            shape = referred;
        }
        TreeNode tree{};
        tree.name = rust::String(utf8(shape));
        tree.parent = parent;
        tree.transform = matrix(location);
        if (XCAFDoc_ShapeTool::IsAssembly(shape)) {
            tree.component = -1;
            const int32_t self = static_cast<int32_t>(out.nodes.size());
            out.nodes.push_back(std::move(tree));
            TDF_LabelSequence children;
            XCAFDoc_ShapeTool::GetComponents(shape, children, false);
            for (const TDF_Label& child : children) {
                node(child, self, XCAFDoc_ShapeTool::GetLocation(child));
            }
        } else {
            tree.component = part(shape);
            out.nodes.push_back(std::move(tree));
        }
    }
};

} // namespace

namespace {

StepRead read(rust::Slice<const uint8_t> bytes, double deflection, double angle) {
    std::string text(reinterpret_cast<const char*>(bytes.data()), bytes.size());
    std::istringstream stream(text);
    Handle(TDocStd_Document) document;
    XCAFApp_Application::GetApplication()->NewDocument("MDTV-XCAF", document);
    STEPCAFControl_Reader reader;
    reader.SetNameMode(true);
    reader.SetColorMode(true);
    if (reader.ReadStream("model.step", stream) != IFSelect_RetDone) {
        throw std::runtime_error("This is not a STEP file OpenSpindle can read.");
    }
    if (!reader.Transfer(document)) {
        throw std::runtime_error("The STEP file holds nothing OpenSpindle can read.");
    }
    Walk walk;
    walk.shapes = XCAFDoc_DocumentTool::ShapeTool(document->Main());
    walk.colors = XCAFDoc_DocumentTool::ColorTool(document->Main());
    walk.deflection = deflection;
    walk.angle = angle;
    TDF_LabelSequence roots;
    walk.shapes->GetFreeShapes(roots);
    for (const TDF_Label& root : roots) {
        walk.node(root, -1, TopLoc_Location());
    }
    XCAFApp_Application::GetApplication()->Close(document);
    return std::move(walk.out);
}

} // namespace

// OpenCASCADE's own exceptions are not std::exception, which is all cxx hands to Rust.
StepRead read_step(rust::Slice<const uint8_t> bytes, double deflection, double angle) {
    try {
        return read(bytes, deflection, angle);
    } catch (const Standard_Failure& failure) {
        throw std::runtime_error(std::string("OpenCASCADE could not read the STEP file: ") +
                                 failure.GetMessageString());
    }
}

} // namespace openspindle
