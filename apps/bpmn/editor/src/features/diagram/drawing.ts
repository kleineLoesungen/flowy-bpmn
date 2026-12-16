import Viewer from 'bpmn-js/lib/Viewer';

import { flowyModdle } from './flowy-moddle';
import { fromStandard } from './standard-form';

/**
 * Draws `xml` as SVG without showing it, as the editor would after deploying
 * (ADR 25); for versions that have no diagram yet. The drawing needs a place
 * in the page to measure labels, so a viewer sits outside the visible area
 * for the moment.
 */
export async function drawing(xml: string): Promise<string> {
  const container = document.createElement('div');
  container.setAttribute('aria-hidden', 'true');
  container.style.cssText = 'position:fixed;left:-10000px;top:0;width:1600px;height:900px;';
  document.body.append(container);
  const viewer = new Viewer({ container, moddleExtensions: { flowy: flowyModdle } });
  try {
    await viewer.importXML(fromStandard(xml));
    const { svg } = await viewer.saveSVG();
    return svg;
  } finally {
    viewer.destroy();
    container.remove();
  }
}
