"""Writes chaos.bpmn: lanes, a loop back to another lane, a parallel block, a bypass and a note, scattered."""
import random

random.seed(7)
LANES = [("Lane_A", "Antragsteller", "antragsteller", ["Start", "Fill", "Fix", "EndNo"]),
         ("Lane_H", "Personal", "hr", ["Check", "G1", "Split", "A", "B", "Join", "G2", "Ask", "Merge", "EndYes"])]
NODES = {"Start": ("startEvent", "Bestellung nötig"), "Fill": ("userTask", "Antrag ausfüllen"), "Fix": ("userTask", "Nachbessern"),
         "EndNo": ("endEvent", "Abgelehnt"), "Check": ("userTask", "Prüfen"), "G1": ("exclusiveGateway", "OK?"),
         "Split": ("parallelGateway", ""), "A": ("userTask", "Buchen"), "B": ("userTask", "Informieren"),
         "Join": ("parallelGateway", ""), "G2": ("exclusiveGateway", "Rückfrage?"), "Ask": ("userTask", "Rückfrage stellen"),
         "Merge": ("exclusiveGateway", ""), "EndYes": ("endEvent", "Bestellt")}
FLOWS = [("F1", "Start", "Fill", ""), ("F2", "Fill", "Check", ""), ("F3", "Check", "G1", ""), ("F4", "G1", "Fix", "nein"),
         ("F5", "Fix", "Check", ""), ("F6", "G1", "Split", "ja"), ("F7", "Split", "A", ""), ("F8", "Split", "B", ""),
         ("F9", "A", "Join", ""), ("F10", "B", "Join", ""), ("F11", "Join", "G2", ""), ("F12", "G2", "Ask", "ja"),
         ("F13", "G2", "Merge", "nein"), ("F14", "Ask", "Merge", ""), ("F15", "Merge", "EndYes", ""), ("F16", "G1", "EndNo", "abgelehnt")]
SIZE = {"startEvent": (36, 36), "endEvent": (36, 36), "userTask": (100, 80), "exclusiveGateway": (50, 50), "parallelGateway": (50, 50)}
out = ['<?xml version="1.0" encoding="UTF-8"?>',
       '<bpmn:definitions xmlns:bpmn="http://www.omg.org/spec/BPMN/20100524/MODEL" xmlns:bpmndi="http://www.omg.org/spec/BPMN/20100524/DI" '
       'xmlns:dc="http://www.omg.org/spec/DD/20100524/DC" xmlns:di="http://www.omg.org/spec/DD/20100524/DI" xmlns:flowy="urn:flowy:bpmn:1" '
       'id="Defs" targetNamespace="https://flowy.invalid/bpmn">',
       '<bpmn:collaboration id="Collaboration_1"><bpmn:participant id="Participant_1" name="Bestellung" processRef="P" /></bpmn:collaboration>',
       '<bpmn:process id="P" isExecutable="true"><bpmn:laneSet id="LS">']
for lid, name, role, refs in LANES:
    out.append(f'<bpmn:lane id="{lid}" name="{name}" flowy:role="{role}">' + "".join(f"<bpmn:flowNodeRef>{r}</bpmn:flowNodeRef>" for r in refs) + "</bpmn:lane>")
out.append("</bpmn:laneSet>")
for nid, (kind, name) in NODES.items():
    out.append(f'<bpmn:{kind} id="{nid}"' + (f' name="{name}"' if name else "") + " />")
for fid, s, t, name in FLOWS:
    out.append(f'<bpmn:sequenceFlow id="{fid}" sourceRef="{s}" targetRef="{t}"' + (f' name="{name}"' if name else "") + " />")
out.append('<bpmn:textAnnotation id="Note"><bpmn:text>Vier-Augen-Prinzip</bpmn:text></bpmn:textAnnotation>')
out.append('<bpmn:association id="Assoc" sourceRef="Check" targetRef="Note" />')
out.append("</bpmn:process>")
out.append('<bpmndi:BPMNDiagram id="D"><bpmndi:BPMNPlane id="Plane" bpmnElement="Collaboration_1">')
out.append('<bpmndi:BPMNShape id="Participant_1_di" bpmnElement="Participant_1" isHorizontal="true"><dc:Bounds x="100" y="100" width="1400" height="600" /></bpmndi:BPMNShape>')
centre = {}
for index, (lid, _, _, refs) in enumerate(LANES):
    top = 100 + index * 300
    out.append(f'<bpmndi:BPMNShape id="{lid}_di" bpmnElement="{lid}" isHorizontal="true"><dc:Bounds x="130" y="{top}" width="1370" height="300" /></bpmndi:BPMNShape>')
    for ref in refs:
        w, h = SIZE[NODES[ref][0]]
        x, y = random.randint(160, 1350), random.randint(top + 20, top + 280 - h)
        centre[ref] = (x + w / 2, y + h / 2, w, h)
        out.append(f'<bpmndi:BPMNShape id="{ref}_di" bpmnElement="{ref}"><dc:Bounds x="{x}" y="{y}" width="{w}" height="{h}" /></bpmndi:BPMNShape>')
for fid, s, t, _ in FLOWS:
    (sx, sy, *_), (tx, ty, *_) = centre[s], centre[t]
    out.append(f'<bpmndi:BPMNEdge id="{fid}_di" bpmnElement="{fid}"><di:waypoint x="{sx:.0f}" y="{sy:.0f}" /><di:waypoint x="{tx:.0f}" y="{ty:.0f}" /></bpmndi:BPMNEdge>')
cx, cy, *_ = centre["Check"]
out.append(f'<bpmndi:BPMNShape id="Note_di" bpmnElement="Note"><dc:Bounds x="{cx + 60:.0f}" y="{cy - 120:.0f}" width="140" height="40" /></bpmndi:BPMNShape>')
out.append(f'<bpmndi:BPMNEdge id="Assoc_di" bpmnElement="Assoc"><di:waypoint x="{cx:.0f}" y="{cy - 40:.0f}" /><di:waypoint x="{cx + 60:.0f}" y="{cy - 100:.0f}" /></bpmndi:BPMNEdge>')
out.append("</bpmndi:BPMNPlane></bpmndi:BPMNDiagram></bpmn:definitions>")
open("chaos.bpmn", "w").write("\n".join(out))
